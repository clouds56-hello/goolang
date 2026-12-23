# RFC 0285 · Read live Python mappings by key

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Type sources](0259-python-type-sources.md), [Item reads](0269-python-item-reads.md), [TypedDict defaults](0272-python-typed-dict-get.md), [Iterable items](0273-python-iterable-items.md), [Unannotated parameters](0284-unannotated-python-functions.md)

## Problem

A Python data loader can return a `Mapping[str, Tensor]` whose keys
depend on the model. Goo currently loses the value type when reading
`batch[name]`. Listing every key in a `TypedDict` requires knowing
those names in advance. Copying into a Goo dictionary could load an
entire batch to read one tensor and would hide changes made by Python.

## Guide

Save this as `batches.py`.

```python
from collections.abc import Mapping


def read() -> Mapping[str, int]:
  return {"tokens": 8, "rows": 2}
```

Save the following as `main.goo` next to it.

```rust
use python::batches;
use python::collections::abc::Mapping;

fn count(report: Mapping<str, int>, name: str) -> int {
  let value = report.get(name);
  if value is None { return 0n; }
  value
}

fn main() {
  let report = batches::read();
  for name in report {
    println(name, report[name] + 1n);
  }
  println(count(report, "missing"), report.get("workers", 1n));
}
```

Run `PYTHONPATH=. goo run main.goo -t python` or use `-t native`.

```text
tokens 9
rows 3
0 1
```

`report[0]` fails at compile time because the key must be a string.
Use `report["rows"]` for a required field. A missing key raises the
original Python error. Use `get` when the field can be absent.

## Rules

- Recognize `collections.abc.Mapping` and `typing.Mapping` with key and
  value types through ordinary imports, aliases and Python type sources.
  At a checked boundary require an instance of `collections.abc.Mapping`.
  Keep its identity. Do not enumerate it, ask its length or read any
  value to validate the annotation.
- Use the [live item rules](0273-python-iterable-items.md#rules) for
  both types. A scalar, Python reference, supported tuple or checked
  union can be read directly. Use `PyObject` for an explicitly dynamic
  value. A direct `Any` in a Python mapping annotation leaves that
  component dynamic. The other component keeps its type. Reject explicit
  item types that require a mutable snapshot. Unsupported discovered
  annotations stay dynamic.
- Evaluate the mapping and key once, in that order. Use Python's real
  subscript operation and check its result as the value type. Check
  each read independently, even after mutation through another alias.
  A loop over a mapping yields keys. Apply the same checks to keys,
  values and pairs from `keys()`, `values()` and `items()` when iterated.
- A direct `get(key)` includes `None` in the result. With two positional
  arguments, include the default's Python type instead. Preserve the
  [default rules](0272-python-typed-dict-get.md#rules) for numbers,
  uncertain defaults and mutable results. Call the actual Python
  method once. Keep explicit member declarations ahead of inference.
  Other methods, writes, expansion and exceptions retain Python behavior.
- A discovered Python parameter can accept a compatible Goo dictionary
  using ordinary Python argument conversion. A live Python argument
  stays live. Use known types to check the key and value in overloads.
  Never inspect the contents to choose an overload. Goo declarations
  using `Mapping` require a live Python object.
- An iterable of the same key type can consume the mapping. A checked
  boundary cannot distinguish two specializations of the same mapping
  class by inspecting keys. Reject a union with a Goo dictionary snapshot
  that could match the very same dictionary.
- Use the same semantics in bytecode and the native Python host.
  A reachable Python mapping still requires CPython.

## Alternatives and costs

A local `#[pyi]` interface can describe `__getitem__` on one class.
It requires another declaration for each project that already has
a mapping annotation. Reusing Python's annotation lets Goo rely on
the object's own methods. Read checks cost time and a bad field can
fail late. An unused field is never checked.

## Compatibility

Keep unparameterized imports and literal `TypedDict` fields unchanged.
An annotated Python `dict[str, T]` now returns a
[live `Dict<str, T>`](0306-live-python-containers.md). A Goo
`dict<str, T>` can [share its table](0305-shared-python-dictionaries.md)
when passed into Python.
An annotation previously treated as dynamic can now reject a mismatched
key or result. An unannotated parameter remains available for dynamic
Python behavior. No new runtime class or package format is required.

## Verification

Run the guide on both hosts. Test a mapping with failing iteration and
length queries, ordered keys, custom defaults, changed values, nested
aliases, reentry, invalid annotations and ambiguous overloads. Check a
Python caller passing a PyTorch batch and compare the tensors, hooks
and gradients with Python. Verify diagnostics and portable code.

## Open questions

Mutable mapping write contracts and any change to the representation
of Goo dictionaries are separate decisions.

## Decision and evidence

In the initial migration test a Python stub returning `Mapping[str, int]`
left `stats[name] + 1n` as `PyObject`. A `dict[str, int]` result yielded an
integer after converting the dictionary. A checked read now yields an
integer while the project retains its live object and lookup behavior.

The [host tests](../tests/cli/python_mappings.rs) run the guide and
[exercise](../tests/fixtures/python_mappings.py) custom lookup, changes
between reads, errors, reentry and iteration. Review uncovered a loss
of key checking when the default required a mutable snapshot. The key
contract now holds even when the result must stay dynamic.

The [PyTorch example](../docs/python.md#read-a-live-python-mapping)
matches Python's gradients on a batch that rejects scans. PyTorch's
`load_state_dict` also motivated retaining the key type for
`Mapping[str, Any]`. On both hosts a subclass received the original
state dictionary. A list failed before the override ran.
