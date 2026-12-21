# RFC 0276 · Keep PyTorch parameters and optional gradients typed during an epoch

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Causal epoch](0218-python-training-epoch.md), [Gloo training](0240-parallel-causal-epoch.md), [Named Python views](0266-named-python-views.md), [Iterables](0273-python-iterable-items.md), [Enumeration](0275-python-enumerate-zip.md)

## Problem

The [causal epoch](../workloads/causal_epoch/README.md) builds its
own lists of PyTorch parameters after checking group membership.
The optimizer, pending cleanup and collective routines still
receive `PyObject`. When reading a gradient the checker cannot
tell whether it is a tensor or `None`. That distinction controls
whether AdamW should update a parameter and whether a distributed
worker needs to provide a zero contribution.

## Guide

Use the existing Python API. The update hook can inspect the real
gradients before cleanup. An unused parameter stays out of the
optimizer state even when the optimizer uses weight decay.

```python
import torch
from torch import nn
import causal_epoch


class Predictor(nn.Module):
  def __init__(self):
    super().__init__()
    self.table = nn.Embedding(4, 4)
    self.unused = nn.Parameter(torch.ones(1))

  def forward(self, input_ids):
    return self.table(input_ids)


model = Predictor()
optimizer = torch.optim.AdamW(model.parameters(), lr=0.01)
rows = [{"input_ids": torch.tensor([[1, 2, 3]])}]
updates = []


def record(report):
  assert model.table.weight.grad is not None
  assert model.unused.grad is None
  updates.append(report["tokens"])


causal_epoch.train_epoch(model, optimizer, rows, on_update=record)
assert updates == [2] and model.unused not in optimizer.state
assert model.table.weight.grad is None
```

Inside the Goo optimizer, `let grad: Tensor = p.grad;` must fail.
Read the gradient into a local and narrow it with `is not None`.
A later phase must read it again because the optimizer or Python
caller can replace or clear it.

## Rules

- Keep the public functions, Python calling conventions, reports,
  one-shot input behavior and callback timing. The model, optimizer,
  scheduler, buffers and state remain in Python.
- Give the internally built parameter lists one iterable type with
  a named view of `torch.Tensor`. Accept parameters and other tensor
  subclasses. Check the model's parameter objects during setup.
  Keep the existing membership and uniqueness checks by identity.
  Preserve group order for gradients and model order for broadcasts.
- Read `grad` as `Tensor | None`, including during cleanup. Keep
  the original tensor references and check live attributes when
  used. Avoid copying tensors, collecting a batch stream or
  constructing proxy parameters. Preserve the existing rules for
  clipping, dense gradients, accumulation and optimizer updates.
- Validate worker inputs inside coordinated setup before exchanging
  weights. Keep the same sequence of collectives, count positions
  and failure coordination. A locally unused parameter contributes
  zero only if some other worker used it. Leave a globally unused
  gradient at `None`, including after interruption.
- Build with and without installed annotations. The Python bytecode
  and extension targets use the same rules. No new language feature,
  artifact format or Wasm support is needed.

## Alternatives and costs

A list of gradient snapshots could hold stale values across backward
passes, optimizer steps and failures. A live parameter view costs a
class check on each read and keeps the Python objects available for
autograd, hooks and collectives. Typing the package's own lists keeps
loaders and user-defined optimizers free to choose their own APIs.

## Compatibility

Ordinary PyTorch callers keep their current signatures. A malformed
model returning a non-tensor among its parameters can now fail at
setup with `TypeError` before a loader or optimizer runs. A stale
gradient value can fail at its first typed read. This change does
not add validation of every Python object held by the caller.

## Verification

Run the guide and a rejected gradient assignment. Compare installed
wheels with the original Python loop, including parameter identity,
group order, clipping, optimizer moments, unused and frozen weights,
failure cleanup and exact FP32 and FP64 results. Check the two-rank
Gloo suite for uneven inputs, conditional gradients, mismatched
plans and failure before the first broadcast.

## Open questions

The general types of third-party optimizers, arbitrary model results
and heterogeneous user batches remain decisions for those clients.

## Decision and evidence

Implemented after local discussion and Codex self-review. The
[optimizer](../workloads/causal_epoch/src/optimizer.goo) checks the
model's parameters and retains Python's group order. The
[worker plan](../workloads/causal_epoch/src/parallel_plan.goo)
keeps model order separately for broadcasting. A fresh local
gradient read in each phase keeps cleanup and reduction correct
when Python replaces or clears a gradient.

The [offline checks](../tests/cli/python_epoch.rs) reject an
unguarded gradient and exercise the parameter, flag and index
types. The [Python client](../tests/causal_epoch.py) runs this guide,
checks object identity during clipping and compares nine updates
in each of CPU FP32 and FP64 with PyTorch on both targets, with
and without installed metadata. The [two-worker tests](../tests/parallel_epoch_errors.py)
cover conditional and globally unused weights, replacement by a
noncontiguous view and a setup failure confined to one rank.
Both workers stop before reading the first batch on setup failure.
