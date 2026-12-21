# RFC 0287 · Move BytePredictor.forward independently

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Byte predictor](0264-byte-predictor-migration.md), [Predictor view](0267-byte-predictor-view.md), [Python instance methods](0286-python-instance-methods.md)

## Problem

The [training client](../examples/causal_epoch/host.py) can already
replace its model and collator together. A project may want to keep a
custom Python constructor, an existing subclass and a data loader while
trying the compiled forward pass. That is a smaller change to review
and makes it easier to locate a difference in training.

## Guide

Install the [predictor and epoch packages](../workloads/byte_predictor/README.md#try-the-migration)
for the same interpreter. From the repository root, run the following
in the Python environment with PyTorch installed.

```python
import torch
import byte_predictor
from examples.causal_epoch.host import BytePredictor, collate


class Model(BytePredictor):
  forward = byte_predictor.forward


model = Model()
batch = collate([torch.tensor([0, 1, 2]), torch.tensor([3, 4])])
logits = model(**batch)["logits"]
assert logits.shape == (2, 3, 256)
logits.sum().backward()
assert all(p.grad is not None for p in model.parameters())
```

For the complete run, pass `--goo-forward` to the client. Passing
`attention_mask=False` to this model raises `TypeError`. Keep the
mask tensor returned by the Python collator.

## Rules

- Export the existing Goo body as `byte_predictor.forward` on
  both targets. Accept `model`, `input_ids` and `attention_mask`. Reuse its
  checked model view and tensor arguments. Read the current registered
  child modules and return the same `{"logits": tensor}` result.
- Keep `make_model` and `collate` available. The client with no model
  flag still runs without the predictor package. Use exactly one of
  `--goo-forward`, `--goo` or `--rotary` to opt into a change.
- With `--goo-forward` inherit the Python constructor and keep the
  original Python collator, loader, AdamW settings and epoch calls.
  Accept Python positional and keyword calls, run module hooks and
  keep the original parameter names.
- Support both Python targets. This workload requires PyTorch.
  Native and WebAssembly programs without Python are unaffected.

## Alternatives and costs

A Python wrapper could pass `self` explicitly and mirror the signature.
Class assignment keeps one implementation of the argument checks.
This public function commits the package to a specific model layout.
A different architecture still needs its own forward pass. There is
no assumption that moving the body makes PyTorch operations faster.

## Compatibility

Adding the export does not change the existing constructor, model
weights, training data or wheel dependencies. The default client and
`--goo` continue to use their existing implementations.

## Verification

Compare hook order, replaced layers, state transfer, input errors,
logits, gradients, parameter values, AdamW state and reports after
every update. Use FP32 and FP64. Run the guide and compare all five validation
reports using installed wheels for both targets.

## Open questions

Whether a Python project also wants to move its constructor or
collator depends on the project.

## Decision and evidence

Both migration paths use the [same Goo function](../workloads/byte_predictor/src/model.goo).
The [client](../examples/causal_epoch/host.py) selects the smaller
change with `--goo-forward`. This lets projects keep their Python
initializer and collator while exercising the compiled method.

The [test](../tests/byte_predictor.py) runs this guide, observes the
method on the subclass and verifies that neither the Goo constructor
nor its collator runs in this mode. The two installed wheels matched
all seven gradients, weights, optimizer state and reports after each
of three updates at both precisions. The five validation reports
matched the [original run](../workloads/causal_epoch/README.md#run-the-client)
on CPU, down to the last printed digit.
