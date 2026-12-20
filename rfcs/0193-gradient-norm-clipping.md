# RFC 0193 · Clip the global gradient norm

**Status** Implemented
**Opened** 2026-12-20
**Related work** [In-place kernel outputs](0178-tensor-kernel-outputs.md), [microbatches](0182-gradient-accumulation.md), [shared weights](0191-tied-embeddings.md)

## Problem

A single update can have an unusually large gradient even when
each individual component is small. Microbatch gradients may point
in opposite directions. Limiting each piece separately can change
the direction of their sum. Shared token weights add another reason
to compute the norm only after all uses have contributed.

## Guide

Set an L2 norm limit for the full batch and keep that setting when
resuming. The reported norm is measured before rescaling.

```sh
GOO_MAX_GRAD_NORM=0.5 GOO_MICRO_BATCH_SIZE=3 GOO_STEPS=5 GOO_SAVE_STATE=clip.pt goo run workloads/byte_lm -t python
GOO_MAX_GRAD_NORM=0.5 GOO_MICRO_BATCH_SIZE=3 GOO_STEPS=2 GOO_RESUME=clip.pt goo run workloads/byte_lm -t native
```

The same option applies to an installed trainer. Each use of a
shared parameter contributes to the gradient. The norm includes
the accumulated result once.

```python
import torch
import byte_lm

torch.manual_seed(42)
model = byte_lm.create_transformer(options={"tie_embeddings": True})
optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
byte_lm.set_micro_batch_size(model, 3)
byte_lm.set_max_grad_norm(model, 0.5)
assert byte_lm.last_grad_norm(model) is None
rows = torch.arange(40).reshape(5, 8)
loss = byte_lm.train_step(model, optimizer, rows[:, :-1], rows[:, 1:])
before = byte_lm.last_grad_norm(model)
assert loss.isfinite() and before.isfinite() and not before.requires_grad
after = torch.cat([p.grad.flatten() for p in model.parameters()]).norm()
assert after <= 0.50001
```

`set_max_grad_norm(model, -1.0)` raises `ValueError` in Python.
Pass `0.0` to disable the feature.

## Rules

- `GOO_MAX_GRAD_NORM` accepts a finite, nonnegative floating-point
  number. Absent or zero keeps the existing behavior. Reject
  negative, nonnumeric and nonfinite settings before model creation.
  The Python-facing setter `set_max_grad_norm(model, limit)` returns
  `Result<(), str>` in Goo, with checked Python error conversion.
  A rejected setting leaves the prior one intact.
- With a positive limit, complete backward on the full batch,
  including all microbatches and hooks. Then use PyTorch's
  `clip_grad_norm_` with L2 norm and `error_if_nonfinite=True`.
  Rescale the gradients together once, before the optimizer reads
  them. Compute the norm over unique parameters with gradients.
  The optimizer-based path takes its parameters from all of that
  optimizer's parameter groups, so unrelated gradients do not affect
  the update. The clipped SGD paths use the model's parameters.
  Skip absent gradients such as those of frozen parameters.
- The existing clipped SGD kernel still bounds each component of
  the rescaled gradient to `[-1, 1]` during its update. Both the old
  positional kernel and the fused kernel follow this order.
  Sharing an embedding and prediction head does not duplicate the
  parameter in either the norm or the model optimizer.
- `last_grad_norm(model)` returns the detached PyTorch scalar
  measured before clipping, or Python `None` when unavailable.
  Clear it on a successful configuration change and before a new
  clipped update. Leave it unchanged on inference and evaluation.
  Keep it out of model and optimizer state. The command reports it
  at the usual 16-update intervals and on the last update when enabled.
- A nonfinite norm raises before the optimizer or any in-place
  weight update. Clear the report for that failed computation. The
  failed gradients can remain visible until the next zeroing pass.
  The finite check needs a host decision. Reject a positive limit
  with `GOO_CUDA_GRAPH=1` before capture. Ordinary CPU and eager
  CUDA updates use the same PyTorch operation.
- Record only a positive `max_grad_norm` in the full checkpoint's
  training settings. Require an exact float match for a restart.
  Missing means disabled for older states. Keep inference helpers
  and weights-only files independent of training options.

## Alternatives and costs

Clipping each coordinate changes the relative direction. Normalizing
each microbatch can overweight a small last batch or lose cancellation.
A global norm requires a reduction and a possible scale across the
gradients. A strict finite check may synchronize the device. The
default avoids this overhead. A limit on the gradients alone does
not bound the final AdamW parameter update.

## Compatibility

No new compiler, tensor ABI or kernel behavior. Use PyTorch through
the existing Python hosts. No change to portable preprocessing.
Explicit optimizer clients enabling this feature need ordinary
PyTorch parameter groups. The default keeps the prior optimizer
interface and checkpoint settings.

## Verification

Check gradients, norms, losses, parameters and optimizer state against
independent PyTorch computations. Include tied embeddings, omitted
parameters, frozen layers, uneven microbatches, mixed precision, both
SGD paths, disabled and inactive limits and nonfinite failures.
Verify installed modules, reporting, invalid settings, old states
and exact cross-host restarts. Run a small controlled comparison of
held-out loss and time with and without clipping.

## Open questions

A future graph-safe failure policy could use a device-side condition.
It must specify optimizer state advancement and error reporting.

## Decision and evidence

Implemented [clipping](../workloads/byte_lm/src/clipping.goo) at the
boundary between accumulating gradients and applying each update.
[Independent PyTorch checks](../tests/gradient_norm.py) compared FP32
and BF16 training on CPU, including AdamW parameter groups, frozen
and shared weights, both SGD paths and uneven microbatches. Injected
NaN and infinity stopped all three update paths before weights or
optimizer state changed. Cross-host restarts matched the uninterrupted
updates and norm reports. The eager finite check is incompatible
with graph capture.

In the [three-seed trial](../workloads/byte_lm/README.md#compare-gradient-limits-on-held-out-text)
60 of 384 updates exceeded 0.5. At the same update budget that limit
slightly increased validation loss for two seeds and slightly reduced
it for one. The default remains disabled.
