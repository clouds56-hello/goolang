# RFC 0280 · Check the reporters used by a causal epoch

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Parallel training](0240-parallel-causal-epoch.md), [Catching Python exceptions](0248-python-attempt.md), [Checked Python calls](0258-python-callable-ascription.md), [Live parameters](0276-causal-epoch-parameters.md), [Optional callbacks](0279-python-optional-callbacks.md)

## Problem

The [causal epoch](../workloads/causal_epoch/README.md) accepts three
kinds of observer. Their call sites all see a `PyObject`. Goo cannot
catch an accidental exchange of an update report for two tensors.
Parallel setup also constructs an optimizer step, discards it and
reconstructs the step from its original inputs after agreement.

A parameter check on entry would let a worker with a bad reporter
return while its peers wait for a collective. These APIs already
promise a named `ValueError` for bad reporters. Keep the public
boundary and check the function types inside the operation.

## Guide

Install either [training wheel](../workloads/causal_epoch/README.md#run-the-client)
in a Python environment with PyTorch. An update hook runs while
the current gradients are available. Its result is ignored.

```python
import torch
import causal_epoch


class Predict(torch.nn.Module):
  def __init__(self):
    super().__init__()
    self.table = torch.nn.Embedding(7, 7)

  def forward(self, input_ids):
    return self.table(input_ids)


model = Predict()
optimizer = torch.optim.SGD(model.parameters(), lr=0.01)
row = {"input_ids": torch.tensor([[0, 1, 2, 3]])}
seen = []


def record(metrics):
  assert model.table.weight.grad is not None
  seen.append((metrics["updates"], metrics["tokens"]))
  return False


result = causal_epoch.train_epoch(model, optimizer, [row, row], on_update=record)
assert seen == [(1, 3), (2, 3)]
assert result["tokens"] == 6 and model.table.weight.grad is None
assert causal_epoch.evaluate(model, [row], on_batch=None)["tokens"] == 3
```

Passing `on_update=False` raises `ValueError` before reading a row.
In the Goo implementation, calling the narrowed update reporter
with a string instead of a Python dictionary is a type error.

## Rules

- Preserve the public signatures, default arguments, error messages
  and validation order. A missing reporter or `None` disables the
  corresponding call. Check callability before reading the loader.
  Save a supplied object under the operation's function type with
  `$`. Do not inspect the Python signature or call it during setup.
- The optimizer stores an optional `(py::dict) => ()`. Pass the
  original group report after stepping the optimizer and scheduler
  and before clearing gradients. Each group gets its own dictionary.
- Evaluation uses an optional `(Tensor, Tensor) => ()`. Give it
  detached dense logits and targets as before. Check the results
  of `detach()` as Python tensor references. Completion scoring
  uses an optional `(py::list) => ()` for the Python list of row
  records. Neither kind of reporter can alter the final totals
  by modifying a report container.
- Pass positional arguments once. Discard successful results. Keep
  Python exceptions, gradient cleanup, restoration of model modes
  and the existing rules for stopping before the next input.
- During parallel setup, return the plan and the checked optimizer
  step together. Use `PyObject::attempt` so a Goo function value
  can stay in Goo. Convert a validation error to `ValueError` and
  preserve an existing Python exception. Reduce the failure flag
  on all workers before exchanging signatures or broadcasting
  weights. A peer that succeeded locally raises `RuntimeError` on
  remote failure. Exchange only the presence of reporting.
- Keep the separate callback heap for repeated groups and updates.
  Setup only runs once. Per-group tensor temporaries on the native
  extension must still be released between groups.

## Alternatives and costs

An exported optional function parameter is a good fit for a local
[gradient reader](../docs/python.md#read-a-live-tensor-gradient).
The epoch has its own validation order and distributed failure
handling. A dynamic entry and a checked local function preserve
both at the cost of retaining a small closure while the loop runs.

## Compatibility

This is a workload change. Existing functions, methods and callable
objects keep working on both Python targets. A custom `detach()`
returning a non-tensor now fails with `TypeError` before that value
can reach an evaluation hook. The compiler, standalone native
programs and Wasm acquire no new operation.

## Verification

Check accepted and rejected calls without an interpreter. Run the
guide in both installed wheels. Compare CPU gradients, optimizer
state, reports and nested evaluation against Python. Test ignored
return values, exception identity, one-shot iterators, cleanup,
completion records and invalid detached values. Check invalid
setup on just one of two Gloo workers before any model change,
loader consumption or optimizer reset.

## Open questions

Independent Python declarations for the keys of each report and
a new public reporting API would require separate design choices.

## Decision and evidence

[RFC 0282](0282-causal-epoch-reports.md) gives the update dictionary
the `EpochReport` view while retaining the Python calling convention.

Implemented. The [optimizer](../workloads/causal_epoch/src/optimizer.goo)
retains an optional function after validating the Python object.
[Setup](../workloads/causal_epoch/src/parallel_plan.goo) returns the
plan and that same optimizer step. The [coordinator](../workloads/causal_epoch/src/collectives.goo)
handles Python exceptions and Goo validation failures on all workers.
A direct entry check would break agreement when only one worker
receives a bad reporter.

Both hosts previously passed a string returned by a custom `detach()`
to the evaluation reporter. The [error tests](../tests/causal_epoch_errors.py)
now verify checked tensors, object identity, cleanup and unconsumed
inputs. [Static checks](../tests/cli/python_epoch.rs) reject a
wrong argument at each call site without importing PyTorch.
The [training client](../tests/causal_epoch.py) runs the guide and
compares gradients, optimizer state, scheduler steps and validation
against Python. The [completion tests](../tests/rotary_scoring.py)
check the list of records and interruptions. The [worker tests](../tests/parallel_epoch_errors.py)
passed with the bytecode and extension roles reversed, including
a bad hook or a raised exception on just one worker.
