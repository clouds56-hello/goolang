# RFC 0196 · Typed batches and errors in Python callbacks

**Status** Implemented
**Opened** 2026-12-20
**Dictionary revision** [RFC 0199](0199-python-dictionaries.md) extends callback inputs and outputs to dictionaries with string keys.
**Related work** [Python callbacks](0167-python-callbacks.md), [Python errors](0187-python-result-errors.md), [sequence results](0194-python-sequence-results.md)

## Problem

A Python library can retain a Python callable and later pass it a
list of samples. For example, a data loader might give an entire
batch to its collation function. A Goo callback can currently see
that list only as a `PyObject`. It has to check each value itself.
It also needs a way to report a validly typed but unusable sample
to its caller, such as a row too short for a next-token prediction.

## Guide

Python's `map` retains the callback after `pairs` returns. The first
two rows work. The third row is missing a prediction target.

```rust
use python::{PyObject, builtins as py};
use python::contextlib::suppress;

fn split(row: [i32]) -> Result<([i32], [i32]), str> {
  if row.len() < 2 { return Result::Err("expected two tokens"); }
  Result::Ok((row[..row.len() - 1], row[1..]))
}

fn pairs() -> PyObject {
  py::map(PyObject::callback(split), [[2, 7, 4], [5, 9], [1]])
}

fn main() {
  let rows = pairs();
  println(str(py::next(rows)));
  println(str(py::next(rows)));
  with suppress(py::ValueError) { py::next(rows); }
  println(split([1]).is_err());
}
```

```text
([2, 7], [7, 4])
([5], [9])
true
```

Passing `[True, 2]` to this callback in Python raises `TypeError`
before `split` runs. A one-token list reaches `split` and raises
`ValueError("expected two tokens")`. Both failures leave the callable
available for another use.

## Rules

- Extend `PyObject::callback` on both Python hosts. Accept nested
  lists and fixed tuples of supported scalar values, `bytearray`,
  `None` and `PyObject` for both inputs and outputs. Resolve aliases.
  Keep all parameters positional and required. Keep `()` as a result
  that returns Python `None`. Reject unit fields, mappings, callbacks
  as fields, unsupported nominal types and nested `Result` values.
- Validate each argument before entering the callback body, using
  [the checked result rules](0194-python-sequence-results.md). Each
  input list has at most 4,194,304 elements. Check every field in
  order. Reject subclasses and wrong lengths. Require `i32` to be in
  range and do not convert a Boolean, string or float to an integer.
  Errors in argument checking reach the Python caller directly.
- Make independent snapshots of typed lists and `bytearray` values
  on entry and return, including separate occurrences inside tuples.
  Preserve references to opaque `PyObject` fields. An output built
  from a capture must remain usable and unchanged by later Python
  edits to an earlier result. Use normal Goo limits for a result
  built by the callback. No implicit conversion of a general iterable.
- Accept an outer `Result<T, str>` or `Result<T, PyObject>` as the
  callback's return type. On `Ok`, return the supported result `T`
  using the same rules. On `Err`, raise `ValueError` with the message
  or raise the original Python exception instance. Reject an object
  that is not an exception instance with `TypeError`. A Python exception
  raised inside the callback continues to propagate unchanged.
- `PyObject::callback` explicitly requests the Python boundary.
  Apply the same rules to named functions, bound methods and lambdas
  of the same type. A direct Goo call retains its `Result`. Keep the
  explicit `#[python(raises)]` rule for ordinary exported functions.
- Preserve capture lifetime and Python references, including on
  failure, nested entry and use from other threads in the same
  interpreter. Do not make multiprocessing or serialization promises.

## Alternatives and costs

A caller can use `PyObject` for a dynamically shaped batch or a large
tensor. Checking and snapshotting nested lists costs time and space
proportional to the converted structure. Returning tagged tuples
would require Python library code to know Goo's internal `Result`
layout. An attribute on a named function alone cannot describe the
behavior of a bound method or a closure after passing it as a value.

## Compatibility

Existing callback signatures and their checks remain valid. These
collection and `Result` signatures were previously rejected. The
rule applies to bytecode, native Python hosting and extensions.
Wasm still rejects Python imports. No change to ordinary collection
representations, public value layouts or kernel argument types.

## Verification

Exercise the guide, malformed signatures and runtime failures on
CPython 3.12 through 3.14. Check nested mutations, repeated aliases,
lifetime, error identity, recovery after failure, reentry, threads
and calls from a Python library retaining the adapter. Check a
real batch of token IDs and the existing scalar callback suites.

## Open questions

Worker process serialization and asynchronous callbacks require
separate designs.

## Decision and evidence

Implemented the [callback adapter](../src/check/python.rs) with
[bytecode converters](../src/python/emit/results.rs) and shared
[native boundary code](../src/native/python.rs). Only the Python
adapter unwraps errors. Ordinary Goo calls preserve their result.

The [guide and rejection tests](../tests/cli/python_bindings.rs)
and [Python clients](../tests/fixtures/python_batch_callbacks.py)
passed on CPython 3.12 through 3.14. They cover 300-field tuples,
checked inputs before effects, per-occurrence snapshots, opaque object
identity, a surviving bound method, nested exceptions, threads and
collection after failure. A PyTorch data loader on CPython 3.14 kept
a bound Goo method after the module reference was dropped. The loader
recovered from short rows and wrong token types on both hosts.
Process serialization remains outside this interface.
