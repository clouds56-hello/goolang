# RFC 0218 · Train a Python model for one epoch in Goo

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Accumulation](0182-gradient-accumulation.md), [Python calls](0213-python-call-expansion.md), [Python comparisons](0217-python-comparisons.md)

## Problem

An application can have its own PyTorch model, collator, validation
hooks and optimizer state. Rewriting all of them before trying Goo
makes migration hard to test. Replace one complete loop and compare
it against the original using the same Python objects.

## Guide

Build `goo wheel workloads/causal_epoch --out-dir target/wheels`.
[Install the wheel](../docs/python.md#install-a-compiled-module)
in an environment with the matching CPython and PyTorch. A model
that returns one row of scores for every input token can train
directly from an existing loader.

```python
import torch
from torch import nn
from torch.utils.data import DataLoader
import causal_epoch as loop


class Bigram(nn.Module):
  def __init__(self):
    super().__init__()
    self.table = nn.Embedding(5, 5)

  def forward(self, input_ids):
    return self.table(input_ids)


torch.manual_seed(42)
model = Bigram()
optimizer = torch.optim.AdamW(model.parameters(), lr=0.03)
loader = DataLoader([
  {"input_ids": torch.tensor([1, 2, 3, 4])},
  {"input_ids": torch.tensor([2, 3, 4, 1])},
  {"input_ids": torch.tensor([3, 4, 1, 2])},
], batch_size=1)
updates = []
trained = loop.train_epoch(model, optimizer, loader, accumulate=2,
  max_grad_norm=1.0, on_update=updates.append)
assert trained["updates"] == len(updates) == 2
assert [entry["tokens"] for entry in updates] == [6, 3]
metrics = loop.evaluate(model, loader)
assert metrics["tokens"] == 9 and model.training
```

A group of batches with no scored targets raises `ValueError` before
that optimizer step. In a padded batch, supply `attention_mask` and
use `-100` in `labels` for any additional tokens to exclude.

## Rules

- Provide `train_epoch(model, optimizer, batches, accumulate=1,
  max_grad_norm=0.0, scheduler=None, on_update=None)` and
  `evaluate(model, batches, on_batch=None)` in a separate Goo
  package. Consume a Python iterable once, preserving order. Do
  not require a length, materialize the epoch or look ahead into
  the next group before issuing a full update.
- Each batch is a Python mapping with `input_ids` and optional
  `labels` and `attention_mask`. Require dense int64 IDs and labels
  of shape `[rows, time]` with positive rows and at least two time
  positions. IDs are nonnegative. The default labels are the IDs.
  A mask of the same shape uses bool or int32 or int64 zeros and
  ones. Keep the tensors on their caller-selected device and
  require matching devices. Keep the mapping intact.
- Copy the mapping, remove `labels` and pass all remaining fields
  to `model(**inputs)`. Accept a floating point tensor or an object
  or dictionary exposing `logits`. Require shape `[rows, time,
  vocabulary]` with a nonempty vocabulary. Use the returned logits
  even when an output contains a separate model-specific loss.
- Score the next token. Pair `logits[:, :-1]` with `labels[:, 1:]`.
  Ignore `-100`. With a mask, require both the predicting position
  and its target to be present. This excludes transitions into and
  out of padding. Compute summed cross-entropy on FP32 scores,
  preserving FP64 scores. Count correct argmax predictions at
  scored positions. Reject out-of-range targets and nonfinite loss.
- Return a plain dictionary with `batches`, `rows`, `tokens`,
  `correct`, `loss`, `accuracy` and `updates`. Count scored tokens
  and use these as the denominator for mean loss and accuracy.
  Validation performs zero updates. Reject an empty stream and a
  validation stream with no scored tokens.
- Require a training model with gradients enabled. Keep existing
  per-module training flags, including any frozen submodules in
  evaluation mode. Use a standard optimizer whose groups collectively
  include every trainable parameter exactly once and no parameters
  outside the model. Support dense gradients. Use the caller's
  optimizer state and leave its parameter groups intact.
- Accumulate summed gradients over a positive number of batches.
  Do backward for each batch and release its graph. Divide the
  accumulated gradients once by the group's total scored tokens.
  Allow an ignored batch in a group with other labels. Finish a
  short last group. Reject a group with zero scored tokens.
- Require a finite nonnegative norm limit. Check gradient finiteness
  and optionally clip the normalized global norm when the limit is
  positive. Call `optimizer.step()` once per group, then optional
  `scheduler.step()` and `on_update(report)`. Use a fresh group
  report with that group's statistics and the one-based update
  number in `updates`. The hook can inspect gradients, store metrics
  or run validation. It cannot change a returned report by mutating
  its copy.
- The loop owns gradients for this call. Clear them before the first
  batch and after each update. Clear partial gradients on failure.
  Propagate Python exceptions, including ones from iteration, the
  model or a hook. Earlier steps and side effects remain committed.
  A scheduler or callback failure happens after the optimizer step.
  There is no rollback of a partially failed optimizer.
- Validation calls `model.eval()` under `torch.no_grad()`, including
  the optional callback `on_batch(scores, targets)`. Pass detached
  shifted scores and effective labels, including `-100` where masked.
  Treat these views as read-only. Restore every module's training
  flag even on failure. Do not clear or replace existing gradients.

## Alternatives and costs

Computing the mean of separate batch losses gives a short final batch
too much weight. Buffering all inputs for an update can retain large
batches. Backward on each sum and one division after accumulation
use bounded storage. Extracting per-batch metrics can synchronize a
device. This design favors observable correctness for migration.

## Compatibility

Use either a bytecode or native extension wheel on the Python hosts.
Keep the existing [trainer](../workloads/byte_lm/README.md) and its
files unchanged. The caller handles placement, collation, randomness,
checkpointing and mixed precision. The first tests target one CPU
process, PyTorch, dense gradients and optimizers without closures.
Custom objectives, gradient scaling and distributed reduction are
outside this interface. Python-free targets cannot import PyTorch.

## Verification

Run the same Python client against a reference loop and both installed
wheels. Compare all group reports, ordered callbacks, predicted scores,
tokens, clipped gradients, parameters, scheduler and optimizer state.
Include variable lengths, one-shot input, partial groups, left and
right padding, ignored labels, frozen parameters, mixed module modes,
nested evaluation, malformed inputs and interrupted forward, backward
and callback execution. Confirm exception identity and cleanup.

## Open questions

Which other training objectives can share this interface without
making the model or its return type specific to one library?

## Decision and evidence

Implemented the [epoch loop](../workloads/causal_epoch/README.md)
as a separate Goo package. A Python caller can retain its model,
optimizer, scheduler, batch iterator and validation callbacks.

Both installed wheels matched the [reference client](../tests/causal_epoch.py)
at all nine updates in FP32 and FP64, including every gradient,
weight, AdamW moment, scheduler state and validation prediction.
[Failure checks](../tests/causal_epoch_errors.py) confirmed gradient
cleanup, exception propagation and restoration of mixed training
flags. On one CPU thread the [sample](../examples/causal_epoch/host.py)
reduced mean loss from 5.557514 to 3.114082 on a separate document
with 4,868 next-byte predictions.
