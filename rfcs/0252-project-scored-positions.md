# RFC 0252 · Project only scored positions in causal training

**Status** Proposed
**Opened** 2026-12-20
**Related work** [chunked loss](0233-chunked-projection-loss.md), [parallel epochs](0240-parallel-causal-epoch.md), [completion training](0251-rotary-completion-training.md)

## Problem

A batch with two rows, each containing a 1,009-token prompt and a
16-token answer, currently projects 2,048 hidden states over the
vocabulary. Only 32 predictions affect the objective. Chunking
bounds the size of the intermediate scores but still computes all
of them. A project adapting a decoder to short answers should be
able to omit those unused projections.

## Guide

Install the [decoder](../workloads/rotary_lm/README.md) and the
[training loop](../workloads/causal_epoch/README.md) together.

```python
import torch
import causal_epoch
import rotary_lm

torch.manual_seed(42)
model = rotary_lm.make_decoder(256, width=32, heads=4, layers=1, ff_width=64)
optimizer = torch.optim.AdamW(model.parameters(), lr=0.001)
ids = torch.randint(256, (2, 129))
labels = torch.full_like(ids, -100)
labels[0, -4:] = ids[0, -4:]
labels[1, -2:] = ids[1, -2:]
rows = [{"input_ids": ids, "labels": labels}]
options = dict(loss_chunk_size=4, project_targets_only=True)
trained = causal_epoch.train_epoch(model, optimizer, rows, **options)
checked = causal_epoch.evaluate(model, rows, **options)
assert trained["tokens"] == checked["tokens"] == 6
assert trained["updates"] == 1
```

Each call projects four states followed by two. In the
[rotary trainer](../workloads/rotary_train/README.md#train-on-prompt-and-completion-pairs)
use `GOO_LOSS_CHUNK_SIZE=128 GOO_PROJECT_TARGETS_ONLY=1`. A chunk
size of zero with this flag enabled is an error.

## Rules

- Append `project_targets_only: bool = false` to `train_epoch`,
  `Progress.advance`, `train_parallel_epoch` and `evaluate`. Require
  a positive `loss_chunk_size` when enabled. Retain the checks for
  `forward_hidden`, `project` and the incompatible evaluation observer
  before consuming a batch. Parallel workers must agree on the flag.
- Keep the existing batch, label and mask rules. Run the hidden
  forward once with all the input context. After the causal shift
  and attention mask, gather the hidden states at the positions
  whose next label differs from `-100`. Visit them in row order
  and check all scored labels against the projected vocabulary.
  The final prompt state still predicts the first answer token.
- Project each gathered state once, at most `loss_chunk_size` at
  a time. Keep full vocabulary cross-entropy, score promotion,
  per-token normalization and accuracy. The projection must act
  independently and deterministically on each state as in RFC 0233.
  Its hooks see only the selected positions.
- Accumulate projection gradients per chunk. Propagate hidden
  gradients through the selection and decoder once, including
  paths through prompt context. Preserve tied and frozen weights,
  adapter training, mixed precision, accumulation and cleanup.
- An entirely ignored batch counts its rows and one batch. It
  runs the hidden forward but no projection or backward. An
  update or evaluation with no scored targets still fails. A
  parallel worker with zero local targets may participate in a
  group with a positive global count.
- Read `GOO_PROJECT_TARGETS_ONLY` as `0` or `1`, default `0`.
  Keep the setting in new rotary checkpoints when enabled and
  require the same mode on resume. Either choice works for
  all corpus formats. This affects training and validation
  only. Both CPython hosts support it. Wasm is unchanged.

## Alternatives and costs

Always skipping prompt positions would change hook behavior,
floating-point reduction order and restart results. Retaining
the full projection and masking its loss preserves those calls
but wastes work for sparse supervision. Selection has its own
indexing, synchronization and storage costs. Fully scored jobs
can keep their existing configuration. Large prompts still require
decoder activations and attention.

## Verification

Compare dense references against selected positions, losses,
accuracy, gradients, parameters and optimizer states. Include
noncontiguous inputs, padding, ignored batches, invalid labels,
interrupted heads, tied and frozen parameters, adapters and
checkpoint restarts. Exercise CPU and available CUDA on both
hosts and two uneven Gloo workers. Measure real projections,
peak memory and step time with long prompts and short answers.

## Open questions

A future trainer might choose a policy from measured batch
density. The first version keeps the choice explicit.

## Decision and evidence

Proposed to reduce the cost of short-answer fine-tuning.
