# RFC 0214 · Token-weighted data parallel training

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Gradient accumulation](0182-gradient-accumulation.md), [activation checkpointing](0198-activation-checkpointing.md), [prompt and completion records](0200-prompt-completion-records.md), [causal attention](0212-causal-attention.md)

## Problem

Two workers reading different prompt lengths can have very different
numbers of completion labels. Averaging their separate mean losses
would give a short answer too much weight. A model trained across
workers should have the objective of one batch containing all the
examples, including incomplete final batches and masked labels.

## Guide

Use a PyTorch build with CPU Gloo support. On Linux, run two local
workers on the same machine. They use a private file to meet and
the loopback interface to communicate.

```sh
cargo build --release --locked
bun scripts/train_parallel.ts
bun scripts/train_parallel.ts --native
```

The example starts workers with different seeds, distributes
independent records, trains with one AdamW step per global batch
and checks that both workers see the same loss and model.

A Python project with an initialized Gloo process group can keep
its own loader and use a compiled Goo training module on each rank.

```python
import torch
import byte_lm as lm

torch.set_num_threads(1)
model = lm.create_model()
lm.set_attention(model, "sdpa")
lm.set_max_grad_norm(model, 0.5)
replica = lm.data_parallel(model)
optimizer = torch.optim.AdamW(replica.parameters(), lr=0.003)
inputs = torch.tensor([[1, 2, 3]])
targets = torch.tensor([[-100, 3, 4]])
loss = lm.train_parallel_adamw(replica, optimizer, inputs, targets)
assert loss.isfinite()
```

In a project, use a distinct local batch on each worker. Every
worker must enter the same number of updates. Unequal row counts
are fine. Use the original `model` for evaluation and export after
the final synchronized update.

## Rules

- Use the caller's initialized default PyTorch process group with
  the Gloo backend and CPU models. The caller owns process launch,
  data assignment, initialization, timeout and teardown. Importing
  a compiled library and ordinary single-process training never
  initialize a group. Reject an absent group or an unsupported
  backend. All communication in the local example stays on loopback.
- `data_parallel(model)` returns PyTorch DistributedDataParallel
  around a small module whose `forward` calls Goo's `logits`. Keep
  the original model at `replica.module.model`. Use its original
  parameters. Synchronize starting weights from rank zero even
  with different seeds. Support the Goo standard and kernel
  architectures with all weights trainable in FP32, including tied embeddings,
  both attention modes and activation checkpointing.
- All workers must have compatible models. Check dimensions,
  sharing, variant and attention before wrapping. Use identical
  optimizer parameters, hyperparameters and starting optimizer
  states on all ranks. Keep the group, model architecture, training
  mode and optimizer configuration stable. This API does not shard
  the model or optimizer or initialize them from another rank's
  existing optimizer state.
- `train_parallel_adamw(replica, optimizer, inputs, targets, bf16=False)`
  accepts dense CPU int64 matrices of equal local shape. Require
  nonempty rows of width one through the model context. Check
  token IDs against the vocabulary. Allow `-100` only in targets.
  Check local data and reduce a validation result before an update.
  If one worker has invalid data, report an error on every worker
  before stepping any optimizer. Likewise reject a global batch
  with no scored labels. A single rank with all labels ignored
  still participates and contributes a zero gradient.
- Let `N` count all scored labels across all workers and `W` be the
  number of workers. For each local piece use the sum of token
  cross-entropies multiplied by `W / N` in backward. The distributed
  reducer averages gradients across workers. Suppress synchronization
  during earlier pieces and synchronize on each worker's final one.
  Support different batch sizes, local sequence lengths and counts
  of pieces. Count only scored labels, including in partial batches.
  Use the model's loss layout and local microbatch size.
- Run BF16 autocast only around forward and loss when selected.
  Apply one global norm limit after gradient synchronization. A
  worker updates its own optimizer exactly once. Return a detached
  CPU scalar equal to the sum of all unscaled local losses divided
  by `N`. Communicate only fixed-size control values, gradients
  and loss totals during updates. Keep examples on their workers.
- Use Python `ValueError` for coordinated validation failures.
  Unrelated Python failures, failed workers, inconsistent call order
  and transport errors can interrupt a collective. Workers need
  finite timeouts and cleanup. Restart the group after such a failure.
  There is no rollback of a partially completed optimizer step.

## Alternatives and costs

Averaging rank means works only for equal valid-token counts.
Gathering every batch on rank zero duplicates data and removes
parallel computation. DistributedDataParallel reuses PyTorch's
gradient hooks and synchronization. Each worker holds a full model
and optimizer. Communication can cost more than local computation
for a small model. Two workers test correctness and integration,
without promising a speedup.

## Compatibility

Keep the current single-process API, CLI, file formats and portable
programs unchanged. This initial interface covers synchronous CPU
workers with Gloo. GPU collectives, fully sharded training, elastic
membership and distributed input restart need separate verification.

## Verification

Run two simultaneous local workers through bytecode and native
executables, extension clients and fresh installs. Compare with
independent PyTorch over the union of all rows. Check unequal
weights, a zero-label rank, partial accumulation, clipping after
reduction, model agreement, optimizer moments, BF16, activation
checkpointing, invalid inputs and process teardown. Check an
ordinary single-process import without a running group.

## Open questions

How should a distributed sampler store independent rank positions
while allowing exact restarts at a different worker count?

## Decision and evidence

Implemented [data parallel training](../workloads/byte_lm/src/parallel.goo)
with PyTorch DistributedDataParallel over an existing CPU Gloo group.
Workers check the model type and dimensions before synchronization
and reject invalid batches together. Both Python hosts matched
[separate PyTorch reductions](../tests/data_parallel.py) for loss,
gradients, clipping, every parameter and all AdamW moments, including
unequal shards and a worker with no scored labels.

The [two-worker example](../workloads/parallel_records/src/main.goo)
ran through both executable targets. Each worker finished 128 updates
with the same weights and loss, from 5.729567 to 0.006941, and generated
all five training answers. Both kinds of installed wheel also passed.
These CPU checks measure correctness. They do not establish a speedup
or verify a GPU backend.
