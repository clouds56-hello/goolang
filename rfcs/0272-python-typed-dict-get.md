# RFC 0272 · Infer TypedDict.get results

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Dictionary fields](0271-python-typed-dicts.md), [Python calls](0259-python-type-sources.md), [Checked unions](0263-python-union-types.md)

## Problem

Python code often uses `batch.get("labels")` to send unlabeled data
through the same model as training data. Rewriting this as a membership
test followed by a subscript performs two operations. A dictionary
subclass can also implement all three methods differently. Goo already
knows the field type for a literal key.

## Guide

Save this file as `batches.py`.

```python
from typing import TypedDict


class Batch(TypedDict, total=False):
  source: str
  label: int


def read() -> Batch:
  return {"label": 3}
```

Read the optional fields in `main.goo`. A string default gives a
string result. Without a default, narrow the result before using it.

```rust
use python::batches;

fn main() {
  let batch = batches::read();
  let source = batch.get("source", "stdin");
  let label = batch.get("label");
  if label is None { return; }
  println(source.upper(), label + 1n);
}
```

Run `PYTHONPATH=. goo run main.goo -t python` or use `-t native`.

```text
STDIN 4
```

`let label: int = batch.get("label");` fails because the result
can be `None`. Check the value as above or provide an integer
default. To require a present key, write `batch["label"]`.

## Rules

- Recognize a direct `get` method call on a Python `TypedDict` with
  one or two ordinary positional arguments. Require a literal string
  key for a known, live field. Keep a file's explicit `#[pyi]`
  declaration for `get` ahead of inference. A subscript declaration
  describes only `[]`. Other receivers retain ordinary lookup.
- For a field of type `T`, infer `T | None` when the default is
  omitted. Always account for a missing key, including one declared
  required. Python can remove it after the dictionary enters Goo.
  With a default of known type `D`, infer `T | D`. Flatten the union
  and remove duplicate alternatives. A Goo `i32` default reaches
  Python as an integer and contributes `int`.
- Use only evidence available from the expression without running
  it or constraining the default to the field type. Keep the result
  dynamic when the default is dynamic, the key has no supported
  field, the arguments use expansion or keywords, or the result
  requires a mutable copy or an ambiguous Python union. Use the
  same inferred type for overload resolution and checking the call.
- Look up the Python method once, then evaluate each argument once
  in written order, including a default for a present key. Invoke the
  actual bound method. Do not read the dictionary a second time to
  distinguish absence from a stored value or a custom method result.
  Check the returned value against the inferred type. A stored
  `None` is indistinguishable from a `None` default. Python exceptions
  propagate and checked objects keep their identity.
- Both Python hosts use these rules. No change to ordinary Goo
  dictionary methods, checking without Python, or Wasm imports.

## Alternatives and costs

A membership test and guarded subscript remain useful when an absent
key and an explicit `None` need different treatment. Replacing `get`
with those operations would change method lookup, default evaluation
and exceptions. A union can require narrowing, but it describes both
outcomes without guessing which key will exist at runtime.

## Compatibility

A call can acquire a more specific result or a check on the value
returned by a dictionary subclass. Use a `PyObject` receiver for
dynamic dispatch without the inferred result check. Ordinary class
methods named `get` retain their own signatures.

## Verification

Run the guide on both hosts. Test present and absent keys, nested
dictionaries, scalar and object defaults, invalid values, subclass
overrides, exceptions, aliases, overloads, local signatures, mutable
fallback and evaluation order. Try a default in the installed PyTorch
attention options and a label from an existing DataLoader.

## Open questions

Inference for `pop` and `setdefault` would also have to account for
mutation. Other mapping protocols and computed literal keys are
separate decisions.

## Decision and evidence

Implemented after Codex self-review. The [checker](../src/check/python.rs)
uses the same key and default evidence for overloads and checked
calls. The [resolver](../src/resolve/pyi/sources/typed_dicts.rs)
reuses the source field and forms a checked union without adding a
second lookup. Keeping `get` separate from `[]` preserves the behavior
of subclasses that define different operations.

[Client tests](../tests/cli/python_typed_dict_get.rs) cover aliases,
the guide, explicit signatures, nested and scalar defaults, overloads,
dynamic cases and diagnostics on CPython 3.12, 3.13 and 3.14. A
[custom dictionary](../tests/fixtures/typed_dict_get.py) rejects
membership and subscription and verifies that the default can change
an existing value before the method runs. The [attention example](../docs/python.md#read-a-python-typeddict)
and [mixed DataLoader](../tests/fixtures/predictor_mixed.py) ran on
both Python hosts with PyTorch.
