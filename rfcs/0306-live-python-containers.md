# RFC 0306 · Live Python lists, dictionaries and sets

**Status** Implemented
**Opened** 2026-12-24
**Related work** [Python type sources](0259-python-type-sources.md), [mapping reads](0285-python-mapping-reads.md), [shared Goo dictionaries](0305-shared-python-dictionaries.md)

## Problem

Polars can return a Python list of rows. A caller reading the first
row should be able to check its tuple fields without converting every
other row. Python code may still hold the list and change later rows.
Checking the first row cannot establish a type for the rest.

## Guide

Save this helper as `batches.py`.

```python
def incoming():
  return {"ids": [7, "pending"]}


def finish(batch: dict[str, list[int]]):
  batch["ids"][1] = 9
```

Save the caller as `main.goo`.

```rust
use python::{batches, Dict, List};

fn main() {
  let batch = batches::incoming()$Dict<str, List<int>>;
  let ids = batch["ids"];
  println(ids[0] + 1);
  println(ids[1].#try(TypeError).is_err());
  batches::finish(batch);
  println(ids[1]);
}
```

Run `PYTHONPATH=. goo run main.goo -t python` or select `-t native`
on a Python host. Both runs print the same values.

```text
8
true
9
```

## Rules

- Import `List<T>`, `Dict<K, V>` and `Set<T>` from `python`. The longer
  names `PyList`, `PyDict` and `PySet` denote the same classes. These
  imports obey lexical scope. Lowercase `list<T>`, `dict<K, V>` and
  `set<T>` keep their Goo meanings.
- Check the Python class, including subclasses, on entry or ascription.
  Keep the same object. Do not sample, iterate or copy the contents.
  Operations still call Python, including overrides on a subclass.
- Check each indexed list item and dictionary value when read.
  Iteration checks each item when requested. A dictionary iterates
  over keys. Its `get`, `keys`, `values` and `items` operations follow
  the [mapping rules](0285-python-mapping-reads.md). A set supports
  iteration. Slices and calls with uncertain result shapes stay dynamic.
- A nested live container checks its class when it is retrieved. For
  `List<List<int>>`, `matrix[0]` checks for a list and `matrix[0][1]`
  checks for an integer. A tuple checks its arity and every field.
  `PyObject` leaves a component dynamic. Use a concrete type at
  the point of the check. A generic alias such as
  `type Rows<T> = List<(str, T)>;` can supply it as `Rows<float>`.
- Type arguments describe reads. Python owns the objects and may change
  their contents. Goo's Python assignment and method calls keep Python's
  own write behavior. A later typed read checks the new value.
- Read Python `list[T]`, `dict[K, V]` and `set[T]` annotations and their
  `typing` spellings as these live types. Preserve the distinction between
  a concrete class and an abstract `Sequence`, `Mapping` or `Iterable`.
  Emit the built-in generic spellings in Python stubs.
- Keep the ordinary Python call conversions for compatible Goo inputs.
  A [shareable Goo dictionary](0305-shared-python-dictionaries.md) can
  be passed to a Python function expecting `dict`. A compatible
  `Dict<K, V>` parameter or local binding can also refer directly to
  that Goo dictionary. Widen that handle to `Mapping<K, V>` or
  `Iterable<K>`. All aliases observe the same Python writes.
  [RFC 0307](0307-multiple-dispatch.md)
  uses this relationship to rank the concrete dictionary ahead of its
  more general views.

## Alternatives and costs

Eager conversion gives a checked snapshot but scans unused rows and
loses the original container's identity. Sampling a single row can
miss a bad value. Checking every read allows arbitrary aliasing and
costs a check each time a typed item crosses into Goo.

## Compatibility

A Python result annotation can now preserve identity and delay a bad
item error until the corresponding read. Request a checked Goo
snapshot explicitly with `value$[int]` or `value$dict<str, int>`
when validating the whole input is important. Existing Goo annotations
on bindings keep their written contracts.

## Verification

Run the guide, compare both Python hosts and inspect generated MIR.
Exercise aliased edits, nested lookups, iteration, subclasses, invalid
entries, source annotations, Python stubs, and the NumPy and Polars
example. Check that portable targets still reject Python imports.

## Decision and evidence

The design separates the class of a Python object from the types
expected on individual reads. A live handle allows one operation to
consume a small part of a large Python collection.

The [annotation reader](../src/resolve/pyi/sources.rs) resolves Python
container types. The [runtime tests](../tests/fixtures/live_containers.py)
use subclasses that fail on an unexpected scan and check that edits
through aliases remain visible. The [compiler tests](../tests/cli/live_containers.rs)
cover the guide, invalid contracts, generated stubs and the two separate
index operations and checks in MIR. Both Python hosts passed these
tests on CPython 3.12, 3.13 and 3.14.

The [NumPy and Polars example](../examples/numpy_polars.goo) reads
typed rows by iteration and by index. Its equality test uses a full
snapshot when the test needs the entire report.
