# RFC 0185 · Learning rates for restartable training

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Training state](0171-training-state.md), [gradient accumulation](0182-gradient-accumulation.md), [Python defaults](0184-python-default-arguments.md)

## Problem

The trainer fixes AdamW at `0.003` and clipped SGD at `0.1`. Both the
best rate and the number of updates needed to reach it depend on the
model and the data. A longer run may need to lower its rate as training
progresses. Computing progress from the length of the current command
would make a restart change all subsequent updates.

## Guide

Run this from a checkout with PyTorch and a matching interpreter.
Use both commands in the same shell. The first records step three.
The second starts with update four at the peak rate.

```sh
export GOO_LEARNING_RATE=0.002 GOO_WARMUP_STEPS=4
export GOO_DECAY_END=12 GOO_MIN_LEARNING_RATE=0.0002
GOO_STEPS=3 GOO_SAVE_STATE=warm.pt goo run workloads/byte_lm -t python
GOO_STEPS=9 GOO_RESUME=warm.pt goo run workloads/byte_lm -t native
```

Preview the same schedule from an [installed trainer](../workloads/byte_lm/README.md#run-from-a-python-environment).
The function uses only its arguments.

```python
from byte_lm import learning_rate

settings = dict(peak=0.002, warmup_steps=4, decay_end=12, minimum=0.0002)
rates = [learning_rate(step, **settings) for step in (1, 3, 4, 8, 12, 13)]
assert [round(rate, 7) for rate in rates] == [0.0005, 0.0015, 0.002, 0.0011, 0.0002, 0.0002]
assert learning_rate(17, peak=0.001) == 0.001
```

`GOO_DECAY_END=4` with four warmup steps leaves no room to lower
the rate. Choose a later global step, or disable decay by setting the
end and minimum to zero.

## Rules

- `GOO_LEARNING_RATE` selects a positive, finite peak for either
  optimizer. Defaults stay `0.003` for AdamW and `0.1` for clipped SGD.
  Parse the rate and `GOO_MIN_LEARNING_RATE` with Python's float
  conversion. Reject malformed and nonfinite settings. The minimum
  defaults to zero, lies between zero and the peak inclusive and
  requires decay when positive.
- `GOO_WARMUP_STEPS` and `GOO_DECAY_END` accept unsigned decimal
  digits from 0 to 2,147,483,647. Both default to zero. Decay is
  disabled at zero. Otherwise the end must be later than both the
  first update and the last warmup update.
- Use one-based optimizer updates from the start of training. Let
  `s` be the current update and `p = max(1, warmup_steps)`.
  During warmup use `peak * (s / p)`. Use exactly the peak at `p`,
  and keep it afterward when decay is disabled. During decay take
  `t = (s - p) / (decay_end - p)` and use
  `minimum + (peak - minimum) * (1 + cos(pi * t)) / 2`.
  Use exactly the minimum at and beyond the end. A zero rate still
  counts the update and advances the optimizer state.
- Compute the rate once for the entire sampled batch. Set the
  [AdamW](https://docs.pytorch.org/docs/2.15/generated/torch.optim.AdamW.html)
  parameter group's rate before stepping or pass the rate to the
  fused SGD kernel. A short last batch, validation and splitting a
  batch into several passes preserve the update counter. Report
  custom rates at the regular reporting interval and the last step.
- Save a non-default schedule with the training settings. Verify the
  same settings on restart and resume at `saved_step + 1`. The
  schedule does not depend on `GOO_STEPS` or the latest read size.
  Diagnose bad settings and restart mismatches before writing weights
  or state. Checkpoint the most recently used AdamW rate.
- Keep fixed rates available for CUDA graphs. Reject requests for
  warmup or decay with `GOO_CUDA_GRAPH=1` before training. During
  [graph replay](https://docs.pytorch.org/docs/2.15/notes/cuda.html#constraints)
  host-side changes to scalar arguments would be lost.
- Export `learning_rate(step, peak, warmup_steps=0, decay_end=0, minimum=0.0)`
  to Python with Goo defaults. Require a positive integer step and
  validate the configuration as in the trainer.

## Alternatives and costs

A PyTorch scheduler could manage AdamW but would need separate state
and an adapter for the Goo kernel. A closed form using the same
[cosine shape](https://docs.pytorch.org/docs/main/generated/torch.optim.lr_scheduler.CosineAnnealingLR.html)
works for both and needs only the saved update number. Evaluating the
cosine and changing the parameter group take host work. A fixed rate
can skip both operations. Learning-rate selection still needs a
validation corpus and a budget appropriate for the real project.

## Compatibility

With the existing settings, keep both optimizer trajectories,
checkpoint fields and ordinary reports. Clients that pass their own
optimizer or pass an explicit SGD rate keep control over that input.
The trainer targets CPython bytecode, native hosting and extension
clients. Portable source, Wasm and standalone kernel interfaces stay
unchanged.

## Verification

Check endpoints and invalid settings through the CLI and Python.
Compare each rate, gradients, losses, optimizer state and weights
against PyTorch for both optimizers with unequal microbatches,
FP32 and BF16. Interrupt runs inside warmup and decay, swap hosts
and check exact resume including old states and short final batches.
Exercise a clean wheel install. Measure a small real text run with
and without a schedule on the same rows.

## Open questions

Dynamic device rates for replay and schedules driven by held-out
metrics need separate designs.

## Decision and evidence

Implemented the [shared schedule](../workloads/byte_lm/src/rates.goo)
using the global update number. The [Python checks](../tests/learning_rate.py)
compare learning rates, losses, gradients and weights with four
independent PyTorch runs. Both optimizers reproduced interrupted
runs across hosts, including the short final batch. A previous
fixed-rate state still resumed with matching weights and optimizer
data. Dynamic schedules remain unavailable during graph replay.

The [held-out CPU comparison](../workloads/byte_lm/README.md#compare-schedules-on-held-out-text)
used the same token positions for both schedules at each seed.
Cosine decay improved loss on one seed and increased it on two.
Fixed rates remain the default.
