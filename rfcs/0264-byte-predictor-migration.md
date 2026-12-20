# RFC 0264 · Move the existing byte predictor into Goo

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Goo epoch loop](0218-python-training-epoch.md), [Named callbacks](0219-python-keyword-callbacks.md), [Python type checks](0255-postfix-type-ascription.md), [Imported classes](0256-python-class-types.md)

## Problem

The [epoch client](../examples/causal_epoch/host.py) already trains
a Python `BytePredictor`. Changing the architecture to try Goo would
make differences in loss hard to interpret. Keep the model, data,
optimizer, masks and evaluation points fixed. Move just its model
definition, forward computation and collator to Goo.

## Guide

Build and install `workloads/byte_predictor` as a wheel in the
same environment as PyTorch and `causal_epoch`. The original sample
continues to run by default. Pass `--goo` to run the migration.

```python
import torch
from torch.utils.data import DataLoader
import byte_predictor

model = byte_predictor.make_model()
rows = [torch.tensor([0, 3, 4]), torch.tensor([1, 2])]
loader = DataLoader(rows, batch_size=2, collate_fn=byte_predictor.collate)
batch = next(iter(loader))
assert batch["attention_mask"].tolist() == [[True, True, True], [True, True, False]]
logits = model(**batch)["logits"]
assert logits.shape == (2, 3, 256)
logits.sum().backward()
assert all(p.grad is not None for p in model.parameters())
```

Passing a list of Python lists to `collate` is a type error. Supply
one CPU tensor of byte IDs per row as above. A valid zero byte is
distinct from padding.

## Rules

- Build a separate Python wheel with `make_model()` and
  `collate(rows)`. Keep the epoch library independent of model
  architecture. Support bytecode and native extensions. Import
  existing PyTorch modules at runtime on both hosts.
- Use the original initialization order, 256 byte IDs, 32 embedding
  features, one batch-first GRU with 64 hidden features and a linear
  projection to 256 logits. Keep the original child names so a
  `state_dict` can move between implementations.
- Bind a Goo function as the model's `forward` method. Read the
  registered children on each call and invoke the modules through
  Python. Preserve hooks and autograd. Accept `input_ids` and
  `attention_mask` positionally or by name and return a mapping
  containing `logits`. As in the original, padding is on the right
  and the epoch loop masks the loss.
- Use PyTorch's `pad_sequence` and construct a Boolean mask from
  row lengths. Leave file reading, windowing, sampling, DataLoader,
  AdamW and the existing training and evaluation interfaces in place.
  Retain the original Python and rotary paths.
- No new language features, weight format or training loop are
  required. Wasm remains independent of Python.

## Alternatives and costs

A callback that captures the initial children keeps using them after
the user replaces a submodule. Binding the receiver with Python's
`types.MethodType` avoids that difference. Each forward call still
crosses the Python boundary. The comparison targets correctness and
migration effort. It makes no speed claim.

## Compatibility

Existing users of `causal_epoch` need no new dependency. Only the
opt-in path imports the second wheel. This client serves the same
small, right-padded CPU batches as the original. It does not define
a general model interchange or serialization interface.

## Verification

Install each pair of wheels. Run the guide, compare uneven batches,
zero bytes, hooks, child replacement, gradients, AdamW state and
parameter updates with the original model. Run the documented
training and validation files with the same seed and compare every
validation line. Preserve the default sample and `--rotary`.

## Open questions

Multiprocess data loading and saving a whole Python model are
outside this client. Use a state dictionary for parameters.

## Decision and evidence

Implemented after local discussion and Codex self-review.
The [model](../workloads/byte_predictor/src/model.goo) binds its
receiver with `MethodType`. The [collator](../workloads/byte_predictor/src/batches.goo)
uses the original row lengths. Both installed wheels ran the guide
and reproduced [all five validation lines](../workloads/causal_epoch/README.md#run-the-client).
The [comparison](../tests/byte_predictor.py) checked registered
parameters, replacement, copying, hook results, batches, logits,
gradients and three AdamW updates in FP32 and FP64. Both builds also
passed with installed PyTorch type information enabled.

The model first used [local signatures](0257-python-call-signatures.md)
for the three child calls. [RFC 0267](0267-byte-predictor-view.md)
shares those types with other Goo packages through a named view.
The comparison also replaces each
output with an invalid value through a PyTorch hook. Both hosts
raise `TypeError` before entering the next layer and accept a
valid batch after the hook is removed.
