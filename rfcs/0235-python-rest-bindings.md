# RFC 0235 · Tuple rest bindings for Python iterables

**Status** Implemented
**Opened** 2026-12-20
**Related work** [tuple rests](0121-tuple-rest-patterns.md), [Python unpacking](0211-python-unpacking.md)

## Problem

A Python loader can put extra tensors between the inputs and
labels. A shape can have any number of leading batch dimensions.
A fixed tuple pattern checks an exact width. Repeated subscripting
requires an indexable source and handles generators poorly.

## Guide

```rust
use python::{PyObject, builtins as py};

fn report(row: PyObject) {
  let (first, ..extras, label) = row;
  println(str(first), int(py::len(extras)), str(label));
}

fn main() {
  report(py::iter(["text", "positive"]));
  report(py::iter(["text", "mask", "weight", "negative"]));
  let (..batch, time, width) = py::iter([2, 8, 512, 64]);
  println(str(batch), int(time), int(width));
}
```

```text
text 0 positive
text 2 negative
[2, 8] 512 64
```

Use `for (inputs, ..features, labels) in loader` for variable-width
batches. A row with one field raises `ValueError` before the loop
body. Use this operation on finite iterables. A rest consumes the
remaining input even when the pattern discards it.

## Rules

- In the unconditional binding positions of RFC 0211, allow the
  existing tuple pattern with a single `..`, `.._`, `..name` or
  `..mut name` when the subject is a `PyObject`. This includes
  parameters, lambdas, comprehensions, loops and nested fields.
  Keep ordinary scope, alias, mutability and duplicate-name rules.
- The prefix and suffix fields are original `PyObject` references.
  The rest is a `PyObject` holding a fresh Python list of all
  intervening references, in iteration order. Zero intervening
  values produce an empty list. `(..all)` collects every item.
  A whole-value alias keeps the original object. A rest on a
  static Goo tuple still produces a Goo tuple.
- Follow Python extended iterable unpacking. Get the iterator,
  consume the prefix, collect the remainder into a Python list
  and split off the suffix. Collecting the iterator can call its
  iteration method again and ask for a length hint. Do not replay
  the source. Preserve exceptions from iteration or length hooks.
  Underflow raises `ValueError`. Check the entire outer width
  before descending through nested patterns left to right.
- An ignored rest still exhausts a finite source. No rollback of
  iterator side effects is promised on failure. Defaults and the
  body share unpacked parameters even for a generator. Repeated
  binding sites still unpack separately.
- Allow up to 255 leading fields, the prefix width encoded by
  `UNPACK_EX`. The normal aggregate size limit applies to the
  prefix, one rest slot and the suffix together. The Python list
  length is dynamic. Fixed-width unpacking keeps its previous
  limit and never consults a length hint.
- Reject `if let (x, ..tail) = row`, `match`, alternative patterns
  that unpack a Python value and list patterns on a `PyObject`.
  Picking a conditional branch must not consume an iterator.
  Keep Python imports restricted to CPython hosts. Static Goo
  tuple rests retain their behavior on all targets.

## Costs and alternatives

A rest requires storage proportional to the remaining input and
cannot finish on an infinite iterator. Manually pulling the first
item or iterating in a loop remains appropriate for streams.
Returning a Python list keeps item identity and permits existing
Python APIs to consume the result without converting a Goo list.
A second syntax using `*args` would duplicate the tuple rest grammar.

## Compatibility

This extends the previously rejected rest case of RFC 0211.
An exact tuple pattern still attempts at most one extra read.
Goo tuples and lists keep their statically checked patterns,
including the unit value for an empty tuple rest.

## Verification

Compare with Python on CPython 3.12, 3.13 and 3.14. Check both
hosts on single-use iterators, unusual length hints, early and
late errors, nested reentry, discard, callback captures, aliases,
defaults and wide patterns. Test actual tensor batches and shapes.
Rerun the static tuple suites, installed clients and training tests.

## Open questions

Would a future lazy tail operation be useful for unbounded sources?

## Decision and evidence

Implemented for unconditional Python tuple bindings. Reusing the
[pattern plan](../src/check/patterns.rs) lets defaults, captures
and the body share a single unpack at each binding site. The
[bytecode emitter](../src/python/emit.rs) uses `UNPACK_EX`.
The [native bridge](../src/native/python.c) collects the iterator
tail through CPython and roots each new handle before releasing
other objects. A rest has a bounded prefix so the same program
works on both hosts.

The [binding tests](../tests/cli/python_unpack.rs) run this guide
and a 255-field prefix with a 257-field suffix on CPython 3.12,
3.13 and 3.14. The [client](../tests/fixtures/python_rest.py)
compares iteration and length hooks with Python and checks cleanup
after nested calls and suppressed failures. A [PyTorch loader](../tests/fixtures/python_rest_tensors.py)
supplies two, three or four fields and checks tensor identity and
gradients. The [static tests](../tests/conformance/tuple_rest.rs)
still cover Goo tuples on bytecode, Wasm and native Linux.
