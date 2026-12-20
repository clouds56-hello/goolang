# RFC 0209 · Python slices and multiple axes

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Slice assignment](0084-slice-assignment.md), [inclusive slices](0110-inclusive-slices.md), [Python imports](0141-python-imports.md), [Python assignment](0204-python-object-assignment.md)

## Problem

Tensor programs frequently select all rows, a window of columns or
the last token of each sequence. Calling `select` and `narrow` works
for particular tensor libraries. Nested subscripts can also select
different data from a single tuple key. Give a Python receiver the
same information that a Python indexing expression would pass to it.

## Guide

A Goo slice over a Python object constructs a Python slice. An
omitted endpoint becomes `None`. A comma groups the keys into one
tuple. This example needs only Python's standard library.

```rust
use python::builtins as py;

fn main() {
  let row = py::list([10, 20, 30, 40]);
  let tail = row[-2..];
  row[1..3] = [21, 31];
  println(str(row), str(tail));

  let weights = py::dict();
  weights[3, "key"] = 7;
  println(int(weights[(3, "key")]));
}
```

```text
[10, 21, 31, 40] [30, 40]
7
```

With a two-dimensional PyTorch tensor, `ids[.., ..-1]` and
`ids[.., 1..]` give adjacent inputs and labels. For a tensor of
hidden states, `state[.., -1, ..]` selects the last token of every
sequence. Write `scores[.., 0] = 0.0;` to update one column where
the Python library allows mutation. Use the ordinary Python
`py::slice(None, None, -1)` for a step other than one.

## Rules

- Extend [Python assignment](0204-python-object-assignment.md) and
  lookup when the receiver has static type `PyObject`, including type
  aliases and intermediate expressions. A single `start..stop` uses
  a Python slice with the two bounds and a `None` step. Either or both
  bounds can be absent. Use ordinary Python argument conversions for
  supplied bounds. Preserve negative positions and Python object
  identity. Perform no length lookup, normalization or integer
  conversion on behalf of the receiver. Reject inclusive `..=` here.
- With a comma, pass one tuple in written order. Each entry may be an
  ordinary key or a half-open slice. Allow a trailing comma. `x[i,]`
  passes a singleton tuple and `x[i]` still passes `i`. Neither empty
  subscripts nor missing entries such as `x[i,,k]` are valid.
  `x[(i, j)]` keeps its existing meaning. Parentheses around a range
  such as `x[(0..3)]` still pass a range value.
- Evaluate the receiver once, then keys from left to right and slice
  endpoints from start to stop. For a write, evaluate the right side
  last. Keep each evaluated value live across later calls and local
  rebindings. Perform a single Python item lookup or plain assignment.
  An exiting or failing operand prevents the operation. Propagate
  Python exceptions and unwind active context managers normally.
- Python decides whether the result is a copy, view or another object.
  The result type is `PyObject`. Assignment needs no mutable binding
  and performs no implicit read. Compound item writes remain invalid.
- Keep ordinary Goo slices and index protocols unchanged. A comma in
  a subscript requires a Python receiver. Keep explicit tuple keys
  available to Goo code. Preserve lexical name resolution, including
  bindings in macros and default arguments. Python imports still
  require a Python host.

## Alternatives and costs

The explicit tuple and `py::slice` spellings remain useful for
reusable keys and arbitrary step sizes. A Python slice carries the
raw stop bound. Turning `..=last` into an exclusive stop can be
ambiguous for negative or nonnumeric keys. Keep that spelling for
Goo sequences. A comma allocates a Python tuple and each slice
allocates a Python slice, even when the receiver returns a view.

## Compatibility

This extends previously rejected Python expressions. Existing
single-key and Goo slice programs retain their behavior. No new
operator, macro sigil or Python package is required.

## Verification

Check the guide and a custom receiver on both hosts through CPython
3.12 to 3.14. Cover exact key contents and identity, trailing commas,
negative positions, missing bounds, side effects, control flow,
error paths, macros, cleanup, aliases and Goo diagnostics. Check a
real tensor view, write-through behavior and autograd against Python.
Verify existing portable code and both compiler profiles.

## Open questions

A compact spelling for non-unit steps can be considered separately.

## Decision and evidence

Implemented [Python slice and axis keys](../src/check/python.rs)
on both hosts. The parser keeps parenthesized ranges and tuple
expressions distinct from comma-separated subscripts. The bytecode
emitter uses `BUILD_SLICE` and the native host uses `PySlice_New`.
The trainer now uses views for shifting labels, microbatches,
last-token selection and [generation](../workloads/byte_lm/src/generation.goo).

The [host tests](../tests/cli/python_slices.rs) passed with CPython
3.12, 3.13 and 3.14, including order, missing bounds, tuple identity,
scope, diagnostics, early exits, exceptions and reentry.
[NumPy and PyTorch tests](../tests/fixtures/python_slice_views.py)
checked noncontiguous views, writes and gradients on both hosts.
The training, generation, installation and native suites passed.
Debug and release builds agreed on 550 example artifacts.
