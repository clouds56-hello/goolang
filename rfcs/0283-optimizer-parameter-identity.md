# RFC 0283 · Keep checked model parameters in Python optimizer order

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Training loop](0218-python-training-epoch.md), [Gradient types](0276-causal-epoch-parameters.md), [Python keys](0281-python-literal-key-signatures.md)

## Problem

The [epoch setup](../workloads/causal_epoch/src/optimizer.goo) checks
each model parameter as a `ModelParameter`, then remembers only its
integer identity. It later collects unchecked objects from
`group["params"]` into the list used for clipping. PyTorch 2.15.0
declares each group as `dict[str, Any]`. A custom optimizer may have
no annotations and may supply a different kind of mapping.

The model already supplies the evidence Goo needs. Retain the checked
objects until the optimizer selects them. This also keeps an identity
from being recycled if a Python generator drops its last reference.

## Guide

Use a normal optimizer or supply a Python object with `param_groups`,
`zero_grad` and `step`. This small example uses a read-only group and
a single trainable weight. Run it with [causal_epoch](../workloads/causal_epoch/README.md)
installed.

```python
from types import MappingProxyType
import torch
from torch import nn
import causal_epoch


class Predictor(nn.Module):
  def __init__(self):
    super().__init__()
    self.table = nn.Embedding(4, 4)

  def forward(self, input_ids):
    return self.table(input_ids)


class Descent:
  def __init__(self, weight):
    self.weight = weight
    self.param_groups = [MappingProxyType({"params": [weight]})]

  def zero_grad(self, *, set_to_none):
    assert set_to_none
    self.weight.grad = None

  def step(self):
    with torch.no_grad():
      self.weight.add_(self.weight.grad, alpha=-0.1)


model = Predictor()
weight = model.table.weight
optimizer = Descent(weight)
params = optimizer.param_groups[0]["params"]
rows = [{"input_ids": torch.tensor([[1, 2, 3]])}]
before = weight.detach().clone()
report = causal_epoch.train_epoch(model, optimizer, rows)
assert report["tokens"] == 2 and report["updates"] == 1
assert optimizer.param_groups[0]["params"] is params
assert params[0] is weight and weight.grad is None
assert not torch.equal(before, weight)
```

Adding `params.append(weight)` before the call must raise `ValueError`
before the first reset or batch. Supply each trainable parameter once.

## Rules

- Read the model first. Keep a private dictionary from `id(p)` to
  the checked, live `ModelParameter`. Record the identities requiring
  gradients at the same point as today. Keep the existing `TypeError`
  for an invalid model item.
- Traverse the optimizer's groups and their `"params"` entries in Python
  order. Use a single lookup per group during membership validation.
  Let the original Python operations handle mapping access and iteration.
  Never compare or hash tensors. Do not require a particular optimizer,
  mapping or iterator class.
- Remove each identity from the private dictionary with `pop(key, None)`.
  Check the result as `ModelParameter | None`. A missing entry means
  a foreign or duplicate object, including a non-tensor. Preserve the
  existing `ValueError`. Append the selected model parameter after
  narrowing. Reject a model without trainable parameters or a remaining
  trainable identity. An omitted frozen weight is valid.
- Keep the original group dictionaries, lists and tensors intact.
  Retain the existing ordered list of references for repeated updates.
  Never cache gradients across updates. Leave the separate parallel
  settings check, model broadcast order and gradient reduction order
  unchanged. Propagate Python exceptions at their original operation.

## Alternatives and costs

Declaring `"params"` as `Iterable<ModelParameter>` on every group
would validate a foreign object before membership and could change a
`ValueError` to a `TypeError`. Requiring `dict` or `Iterable` could
reject mappings or sequences that the Python loop already accepts.
Converting a whole group would also read unrelated optimizer settings.

The private dictionary replaces the sets of all and already seen
identities. It keeps a reference per unclaimed model parameter during
setup and checks the selected parameter at the dictionary read. It
does not copy tensor storage. The public optimizer stays dynamic.

## Compatibility

The existing Goo type check, Python API, reports and wheel formats
suffice. Bytecode and native extensions use the same rules. The package
requires Python and remains unavailable on standalone Wasm.

## Verification

Run the example and test rejected reads offline. Compare AdamW and an
unannotated optimizer against Python. Verify order, identity, fresh
gradients, one-shot inputs, frozen and unused weights, and early failures
including exceptions raised by Python. Run the CPU client with and
without installed annotations on both Python targets. Check two-worker
setup and updates, including failure before the first broadcast.

## Open questions

The general typing of a mutable Python dictionary and the treatment
of unannotated Goo functions remain separate language decisions.

## Decision and evidence

Implemented after local discussion and Codex self-review. In the old
loop a generated parameter could disappear before the first group
lookup. The [regression test](../tests/causal_epoch.py) reproduced that
failure on both Python hosts. It now compares two updates of the custom
optimizer with a Python reference, observes freshly replaced gradients
and verifies that the parameter is released after the call.

The [offline checks](../tests/cli/python_epoch.rs) exercise the type of
the selected parameter and its optional gradient. The
[validation tests](../tests/causal_epoch_errors.py) preserve the original
exception and batch position across lookup and iteration failures.
The [two-worker test](../tests/parallel_epoch_errors.py) rejects a bad
group on one worker before either broadcasts. All four combinations of
bytecode or extension wheels and default or installed annotations passed
the CPU client.
