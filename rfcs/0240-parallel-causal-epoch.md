# RFC 0240 · Train a causal epoch on uneven worker inputs

**Status** Implemented
**Opened** 2026-12-20
**Related work** [token-weighted parallel training](0214-data-parallel-training.md), [causal epoch](0218-python-training-epoch.md), [chunked projection](0233-chunked-projection-loss.md)

## Problem

Training workers can receive batches with very different amounts of
padding. One may finish reading before the others. Averaging local
loss means changes the objective. Waiting for an exhausted worker's
next backward pass can stall training. A Python project should be able
to keep its loader and optimizer and move the update loop into Goo.

## Guide

Install the rotary and causal epoch wheels. Save this example as
`parallel_train.py` and run `torchrun --standalone --nproc-per-node=2 parallel_train.py`.
Each CPU worker owns a plain model and an optimizer.

```python
import torch
from torch import distributed as dist
import causal_epoch
import rotary_lm

dist.init_process_group("gloo")
try:
  rank = dist.get_rank()
  model = rotary_lm.make_decoder(29, width=16, heads=2, layers=1)
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.001)
  rows = [{"input_ids": torch.tensor([[2, 8, 7, 4]]),
    "attention_mask": torch.tensor([[1, 1, 1, 1 - rank]])}]
  if rank == 0:
    rows.append({"input_ids": torch.tensor([[9, 3]])})
  result = causal_epoch.train_parallel_epoch(model, optimizer, rows)
  assert result["tokens"] == 6 and result["updates"] == 2
  assert result["batches"] == result["rows"] == 3
finally:
  dist.destroy_process_group()
```

A worker can provide no targets in a group. If *all* workers
supply only ignored targets, the call fails before that update.
The caller splits the dataset and manages the group.

## Rules

- Add `causal_epoch.train_parallel_epoch` with the same arguments
  as `train_epoch`. Require an initialized default CPU Gloo group,
  active training with gradients, and contiguous FP32 or FP64 CPU
  parameters. Work with plain modules with matching computation
  and no model collectives. Keep the ordinary API independent of
  process group state.
- Before the first parameter broadcast, check the parameter names,
  order, shapes, types, gradient flags, optimizer grouping and
  training options across ranks. Start from rank zero's weights.
  The caller supplies equivalent optimizer, scheduler, buffer and
  other model state on all workers, including on restart. Parameters
  shared by identity synchronize once. Exclude running statistics
  that change independently during forward.
- On each worker take up to `accumulate` local batches from one
  iterator per update. Stop reading on exhaustion. A finished worker
  continues to participate in reductions and optimizer steps until
  everyone runs out. Handle a final short group and uneven shard
  lengths without repeating examples or adding fake labels.
- Sum losses and gradients locally, including when projecting in
  chunks. Use [PyTorch tensor collectives](https://docs.pytorch.org/docs/stable/distributed#torch.distributed.all_reduce)
  to sum each parameter's contributions across workers. Count a
  missing local gradient as zero if another worker used the
  parameter. Preserve `grad=None` if nobody used it. Divide once
  by the global number of scored targets and clip once per update.
- At each update step the optimizer and optional scheduler on
  every rank. Call `on_update` on each rank with the global group
  report. Count actual batches, rows, targets and correct predictions
  across workers. Count each synchronous update once. Compute loss
  and accuracy from global sums. Reject an empty epoch.
- Coordinate validation, ordinary Python loader, model and update
  errors before peers begin the next collective. Clear pending
  gradients after local work starts, including on errors. Preserve
  previous completed updates. An optimizer, scheduler or hook may
  have changed state before raising. Restore the last consistent
  checkpoint before retrying. Process failure, transport errors,
  interrupts, and callers that never enter the function still
  require the launcher's failure and timeout handling.
- Support CPython bytecode and native Linux, including mixed host
  workers. Keep the package dependency on PyTorch alone. Wasm
  preprocessing stays independent of Python and process groups.

## Costs and alternatives

An explicit reduction loop costs extra synchronization. It supports
an exhausted worker without a dummy forward, keeps the caller's
parameter names and can reuse the chunked loss. Per-worker backward
hooks see local gradients. Optimizer hooks see the normalized global
gradients. A future implementation can group tensors to reduce
communication overhead while preserving these semantics.

## Verification

Run two real processes against a single-process token-summed
reference. Check unbalanced padding, silent workers, repeated
accumulation, tied and unused parameters, clipping, chunking,
AdamW state, scheduler, callbacks, losses and weights. Verify
mismatches and injected failures terminate on every worker and
leave the group reusable where safe. Run the guide, isolated wheels
and single-process training clients.

## Open questions

How should a future launcher persist an iterator position per
worker? Which gradient grouping scheme helps larger jobs?

## Decision and evidence

Implemented [parallel epochs](../workloads/causal_epoch/src/parallel.goo)
using [fixed-size agreement and reductions](../workloads/causal_epoch/src/collectives.goo).
The [setup checks](../workloads/causal_epoch/src/parallel_plan.goo)
require contiguous parameters, check matching options before
broadcast and reject autocast spanning updates. Autocast can be
used inside each forward call.

The [two-worker oracle](../tests/parallel_epoch.py) passed with
mixed bytecode and native workers and both pairs of installed
wheels. Groups with 9, 23 and 12 targets matched a single process
for gradients, parameters, AdamW moments and reports. A separate
run exhausted one worker before the first update. Worst absolute
gradient differences were below 5.13 × 10⁻⁸ for FP32 and 1.67 × 10⁻¹⁶
for FP64. [Failure cases](../tests/parallel_epoch_errors.py)
covered unused gradients, setup mismatch, loader, model,
backward, optimizer and callback exceptions. The guide also
passed under `torchrun` on each host. Existing rotary and
single-process clients passed.
