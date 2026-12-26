# RFC 0308 · Fresh containers in Python arguments

**Status** Implemented
**Opened** 2026-12-26
**Related work** [Python imports](0141-python-imports.md), [omitted annotations](0284-unannotated-python-functions.md), [shared dictionaries](0305-shared-python-dictionaries.md), [live containers](0306-live-python-containers.md)

## Problem

A Polars data frame can start with a dictionary of columns. Names
might be strings, measurements floats and missing readings `None`.
Inferring one Goo value type from the first column rejects the second.
An empty column alone gives the checker no element type to infer.

Stored collections pose a different problem. NumPy's `shuffle` used
to modify a Goo list on bytecode and receive a copy on native. A
callback could even append a string to a Goo list of integers. The
Goo type would still promise an integer on every read.

## Guide

Write the container directly where Python receives it.

```rust
use python::json;

fn main() {
  let text = json::dumps({
    "name": ["oak", "ash"],
    "x": [4.0, None],
    "labels": [],
    "options": {},
  })$str;
  println(text);
}
```

```text
{"name": ["oak", "ash"], "x": [4.0, null], "labels": [], "options": {}}
```

A Goo binding such as `let row = ["oak", 4.0];` still fails because
the elements have different types. Use a tuple for a Goo record, or
pass the list directly to Python. To keep the resulting Python object
for later use, bind the result of a call such as `py::list(["oak", 4.0])`
after importing `python::builtins as py`.

## Rules

- A fresh list or dictionary directly supplied to a dynamic Python
  argument is a Python `list` or `dict`. This applies recursively inside
  fresh lists, dictionaries and tuples, including arguments supplied
  by `*` and `**`. The same rule applies to Python item writes and to
  omitted Goo parameter and result types under RFC 0284.
- Python arithmetic and rich comparisons accept the same inputs
  on either side of an existing Python operand. Membership uses
  these rules when its source is a Python object. For example,
  `[1, 2.5] - array` supplies Python with a fresh list. Evaluate
  each operand once from left to right, including reflected calls.
  Two Goo operands alone never select a Python operation.
- In these value positions `[]` and `{}` create empty containers.
  `None` and `()` still mean Python `None`. An empty function body
  still falls through.
- A Python annotation that selects a unique list, sequence, iterable,
  dictionary or mapping contract checks each supplied field against
  that contract. For example, `list[dict[str, Any]]` checks the row
  shapes and keys while allowing different values in each row.
  Iterating a dictionary checks the keys. An unknown Python object
  keeps the usual Python argument rules. Overload selection never
  reads an element to guess its type.
- Stored Goo collections, explicit Goo parameters including `PyObject`,
  and `#[pyi]` declarations retain their existing type requirements.
  A fresh literal supplies no new implicit conversion between them.
- Evaluate entries once, in source order, key before value. Insert
  each entry before evaluating the next one. A later equal key replaces
  the earlier value. Python handles hashing and equality. A returned
  value or exception stops evaluation. The checker still visits later
  fields. The usual duplicate keyword and string key rules apply to
  `**`.
- Retain Python objects by identity. When passing a Goo value into
  Python, snapshot stored Goo lists, mutable sets, bytearrays and
  memoryviews, including fields of tuples and other containers.
  At an ordinary Python call preserve eligible shared Goo dictionaries.
  When boxing a Goo aggregate at an omitted annotation, snapshot its
  nested Goo dictionaries as in RFC 0284.
- Both CPython hosts use the same checked operations. Portable Goo
  literals and the WebAssembly target retain their existing rules.

## Alternatives and costs

Inferring a union for every Goo collection would change indexing and
mutation far beyond the call site. A Python factory per column adds
boilerplate. Direct construction lets Python retain the original
objects. It requires a separate type check for each annotated field
and an insertion operation for each entry. Copying stored mutable Goo
arguments costs time proportional to their size. When Python needs
to mutate a large buffer, keep the original Python object live.

## Compatibility

A direct `{}` in a dynamic Python argument now supplies an empty
dictionary. Write `None` when the argument means absence. A fresh
dictionary at a Python call uses the built-in class. To share a Goo
dictionary with checked writes, bind it first and pass the binding.

If a Python function used to mutate a Goo list on bytecode, use a
[live Python list](0306-live-python-containers.md) to observe those
writes on both hosts. This rule covers calls from Goo into Python.
Existing parameter checks for callers importing Goo are unchanged.

## Verification

Run the [literal tests](../tests/cli/python_literals.rs) with both
CPython hosts and the [NumPy and Polars example](../examples/numpy_polars.goo).
Check execution order, short circuiting, identity, annotated failures,
and ordinary Goo inference. The guide requires Python and must fail
the WebAssembly check.

## Open questions

This RFC covers direct literals. Comprehensions and named Goo
collections keep their existing inference rules.

## Decision and evidence

Implemented. The [column example](../examples/numpy_polars.goo) uses the same
boundary as JSON and the test API. No library-specific constructor
rules or type probes are needed.
