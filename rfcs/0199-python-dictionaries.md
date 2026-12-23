# RFC 0199 · Typed string dictionaries at the Python boundary

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Sequence parameters](0189-python-sequence-inputs.md), [checked results](0194-python-sequence-results.md), [batch callbacks](0196-python-batch-callbacks.md)

## Problem

Python libraries frequently use records such as
`{"prompt": "sky", "completion": "blue"}`. A Goo program can already
send a dictionary to Python. Reading a batch of records in a typed
binding or a callback requires checking each key and value by hand.
A native extension rejects a dictionary input. A bytecode export
checks the outer type and trusts its contents.

## Guide

On either Python host, read JSON into a typed batch, then let Python
keep a Goo function that computes the length of each string.

```rust
use python::{PyObject, json, builtins as py};

type Record = dict<str, str>;

fn read(text: str) -> Result<[Record], PyObject> = json::loads;

fn lengths(row: Record) -> dict<str, i32> {
  {key: value.len() for (key, value) in row.items()}
}

fn main() {
  let Result::Ok(rows) = read("[{\"prompt\":\"sky\",\"completion\":\"blue\"}]") else { return; };
  let sizes = py::map(PyObject::callback(lengths), rows);
  println(str(py::next(sizes)));
  println(read("[{\"prompt\":7}]").is_err());
}
```

```text
{'prompt': 3, 'completion': 4}
true
```

The input `[{"prompt": 7}]` contains a number where a string was
declared. The checked binding catches the type error. A missing
`"prompt"` key is a separate concern. The caller must check its
required field names.

## Rules

[RFC 0305](0305-shared-python-dictionaries.md) revises the following
rules for packages using Python. A plain input becomes a checked Goo
dictionary on both hosts. A matching Goo dictionary from the same
module can pass through unchanged. Goo passes these dictionaries to
Python calls by reference.

- Extend typed Python binding results, `PyObject::callback` inputs and
  outputs, and native extension parameters to include `dict<str, T>`.
  Resolve aliases. Allow nesting through dictionaries, lists and
  tuples and apply the surrounding boundary's existing rules to `T`.
  Keep existing dictionary output conversions for ordinary exports.
- Require a built-in Python `dict` with exact built-in `str` keys.
  Visit entries in insertion order, checking each key before its
  value. Preserve that order when returning dictionaries. Reject
  subclasses, general mappings, iterable pairs and non-string keys
  with `TypeError`. Do not call user conversion, comparison or
  iteration hooks. An opaque `PyObject` value keeps its identity.
- For typed results and callback arguments apply the existing
  [sequence checks](0194-python-sequence-results.md) to keys and
  values, including Unicode validation, strict `i32` range and the
  per-container bound of 4,194,304 entries. Snapshot each occurrence
  of a typed dictionary, list or byte array entering or leaving a
  callback or returned by a binding. Raise errors before entering
  a callback. Binding conversion failures participate in normal
  exception recovery and context unwinding.
- At ordinary exports, extend the [parameter checks](0189-python-sequence-inputs.md)
  to each entry in a string dictionary before evaluating defaults
  or the function body. Keep host scalar conventions, including
  `i32` wrapping. Bytecode keeps the original dictionary when no
  value changes and copies containers on paths to narrowed integers.
  Extensions take snapshots. A dictionary of opaque fields validates
  the keys. Bytecode-only values keep their existing representation
  and checks.
- Do not add other key types to the new conversions. Wrapping an
  integer key could collapse distinct entries. Keep sets, records,
  unions and unsupported error types outside the new checked result
  and callback rules. Continue to use `PyObject` for arbitrary
  mappings, subclasses or heterogeneous values without a shared type.

## Alternatives and costs

Fixed tuples work well for positional data but require callers to
agree on field order. A record schema could validate field presence
and different value types at the cost of additional type and naming
rules. A string dictionary suffices for many Python datasets and
JSON objects. Visiting all entries costs time proportional to the
converted structure and temporary storage for the entries.

## Compatibility

This revises the outer-only bytecode check from RFC 0189 for string
dictionaries. Previously unchecked invalid values now fail at entry
and nested `i32` inputs now wrap consistently. Other dictionary key
types keep their previous behavior at ordinary bytecode exports.
Previously rejected binding, callback and extension signatures gain
support. No change to Goo's dictionary layout, Wasm, ordinary native
calls or the kernel ABI.

## Verification

Run the guide on both hosts. Exercise nested Python results, ordinary
exports, callbacks, error recovery, input ordering, subclasses, type
aliases, snapshots, wrapping, GC lifetime and defaults across CPython
3.12 through 3.14. Verify installed modules and a real record dataset.

## Open questions

Checked non-string keys, record schemas and arbitrary mapping views
can be considered separately.

## Decision and evidence

Implemented the [dictionary conversions](../docs/python.md#check-string-dictionaries)
on both hosts. This supersedes the string dictionary input exception in
[RFC 0189](0189-python-sequence-inputs.md) and extends checked results
and callbacks. [The same fixture](../tests/fixtures/python_dictionaries.py)
checks key order, nested structures, subclasses, narrowing, snapshots,
cleanup and errors on CPython 3.12, 3.13 and 3.14. The
[installed clients](../tests/wheel_install.py) exercise both targets.

An additional PyTorch data loader retained the typed callback after
its creating module reference was released and recovered after an
invalid key. At 4,194,304 entries a nonstring key reached the type
check. At 4,194,305 entries the size check ran first on both hosts.
Use opaque `PyObject` handles to pass through existing large objects.
