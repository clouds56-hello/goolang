# RFC 0273 · Accept Python iterables of known items

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Python iteration](0205-python-iteration.md), [Type sources](0259-python-type-sources.md), [Iterator items](0270-python-iterator-items.md), [TypedDict](0271-python-typed-dicts.md)

## Problem

The [mixed batch client](../workloads/byte_predictor/README.md#read-mixed-batches-with-typeddict)
visits each batch once. Its signature names a PyTorch DataLoader
and declares a method just to specify the batch type. A Python
caller with a list of cached batches or a generator that transforms
the loader should be able to use the same function.

## Guide

Import `Iterable` to describe what a loop can read. Use `Iterator`
when you need a cursor. Python decides where each pass begins.

```rust
use python::builtins as py;
use python::collections::abc::{Iterable, Iterator};

type Numbers = Iterable<int>;

fn visit(rows: Numbers) {
  for n in rows {
    println(n);
    break;
  }
  println([n + 1n for n in rows]);
}

fn main() {
  let rows = py::list([3, 5, 7])$Numbers;
  visit(rows);
  visit(py::iter(rows)$Iterator<int>);
}
```

```text
3
[4, 6, 8]
3
[6, 8]
```

`let cursor: Iterator<int> = rows;` fails. A list can provide
a cursor but cannot be advanced directly. A Python caller can pass
the original list or generator to a public `visit` function.

## Rules

- Recognize `typing.Iterable` and `collections.abc.Iterable` with
  one type argument through ordinary imports and aliases. Use the
  latter for the runtime instance check. Leave unparameterized
  types and unrelated classes alone. Keep the original Python
  reference. Never invoke `iter` to test the type.
- Apply [the iterator item rules](0270-python-iterator-items.md#rules)
  to explicit types, live fields, return annotations, synchronous
  generators and stubs. A typed iterator can widen to an iterable
  with the same item type. No implicit conversion goes the other
  way. The `iter` protocol and an inferred `__iter__` still require
  an iterator result to describe what a loop receives.
- Each Goo loop or comprehension obtains one Python iterator.
  Check its items on demand, before binding or filtering. Keep
  ordinary exceptions, identity, early exit, resumption, exhaustion
  and mutation between passes. An iterable can be infinite or
  consumable only once. No length query or copy is required.
- A Python consumer controls its own reads. For a discovered
  `Iterable[T]` parameter, accept compatible Goo collections using
  their usual Python representation. Dictionaries iterate over
  their keys. Use known item types when checking arguments and
  resolving overloads. Check unclassified live Python objects
  against the runtime class without inspecting any item. Keep
  uncertain overloads and unsupported annotations dynamic.
  Explicit Goo signatures describe live Python references.
- Keep the same rules on bytecode and native Python hosts. Wasm
  continues to reject Python imports.

## Alternatives and costs

A view per loader works when a client needs loader-specific
methods. A loop alone can share a signature across producers.
Testing by calling `iter` could start workers, allocate a cursor or
change observable state before the loop. The ABC check excludes
objects that rely exclusively on Python's old `__getitem__` sequence
fallback. Those objects can still be used in dynamic loops.

## Compatibility

Some Python annotations that previously yielded `PyObject` can
now expose a stale item type, an argument mismatch or a different
overload. Mutable snapshots and unresolved item annotations remain
dynamic. Empty sources supply no evidence about the item type.
A checked union cannot distinguish two `Iterable` types by reading
their items. Existing module and wheel formats remain valid.

## Verification

Run the guide and rejected case. Test aliases, fields, generators,
callbacks, nested comprehensions, nullable items, overloads,
parameter checks, delayed errors and repeated traversal on both
hosts. Compare a DataLoader, a partially consumed generator and
a Python list of batches against the reference predictor, including
hooks, exact logits, gradients and AdamW updates.

## Open questions

Async iteration, `Generator[Y, S, R]` and checking individual
`next` calls are separate decisions.

## Decision and evidence

Implemented after local discussion and Codex self-review. The
[resolver](../src/resolve/pyi.rs) keeps the stronger iterator result
for `__iter__` and protocol declarations. A live iterable shares the
existing loop path. The [argument checks](../src/resolve/pyi/overloads.rs)
use collection item types, dictionary keys and every tuple field
without walking a Python producer. Review added an empty list case
for optional inputs and nested collection arguments.

[Client tests](../tests/cli/python_iterables.rs) run both guides,
the rejected examples, ordinary modules and stubs. A
[recording source](../tests/fixtures/iterables.py) verifies that
forwarding, early exits and failed checks leave the correct next
item available. The [PyTorch comparison](../tests/fixtures/predictor_mixed.py)
runs the same loop on all three sources on both Python hosts.
The generator resumes after one batch. Hooks, tensor identity,
logits, gradients and AdamW updates match Python, and the three
runs finish with identical weights in FP32 and FP64 on CPU.
