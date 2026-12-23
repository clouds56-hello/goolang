# RFC 0270 · Keep Python iterator items typed and lazy

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Python iteration](0205-python-iteration.md), [Source discovery](0259-python-type-sources.md), [Named views](0266-named-python-views.md), [Item reads](0269-python-item-reads.md)

## Problem

Goo can read a particular block through `model.layers[0]`. In
`for block in model.layers` the block is still a `PyObject`.
Using the subscript result as the loop type would give the wrong
answer for a mapping, whose iterator yields keys. An existing
Python generator such as PyTorch's `named_parameters()` can already
specify exactly what it yields.

## Guide

Use the imported Python iterator type for a stream. An `iter`
signature on a view describes the iterator Python supplies for
this particular source.

```rust
use python::builtins as py;
use python::collections::UserList;
use python::collections::abc::Iterator;

type Numbers = Iterator<int>;

#[pyi]
type Scores: UserList {
  #[protocol(iter)]
  fn rows(self) -> Numbers;
}

fn main() {
  let scores = UserList([10, 20, 30])$Scores;
  println([n + 1n for n in scores]);
  let cursor = py::iter(scores)$Numbers;
  for n in cursor {
    println(n);
    break;
  }
  println([n + 1n for n in cursor]);
}
```

```text
[11, 21, 31]
10
[21, 31]
```

Returning `int` from `rows` fails during checking. The result
describes the iterator itself. Use `Iterator<int>` to describe
its items. A cursor that yields the wrong type fails only when
the loop requests that value.

## Rules

- Recognize one type argument on Python's `collections.abc.Iterator`
  and `typing.Iterator`. Normalize both spellings to the runtime
  class `collections.abc.Iterator`. Resolve imports and aliases
  normally. Keep existing bare class types and unrelated names.
  An iterator is a live Python reference. A check at the boundary
  tests the class without requesting any items.
- Require concrete, live item types as for a checked attribute.
  Support scalars, Python objects, classes, views, fixed tuples,
  and supported unions. Allow type aliases that resolve to such
  types. Reject an explicit item that needs a mutable snapshot.
  Use `PyObject` for a dynamic item. Different item types cannot
  distinguish two iterator arms of a checked Python union.
- Recognize Python `Iterator[T]` annotations in stubs and sources,
  including imported aliases, quoted annotations and inherited
  `Self`. For synchronous generators use only a supported iterator
  result. Items can be [live Python containers](0306-live-python-containers.md).
  Unsupported generators, decorators, asynchronous producers
  and unknown item annotations stay dynamic. Never run
  user code when checking.
- A Python view or file-local `#[pyi] impl` can declare one
  `#[protocol(iter)]` signature. Require only `self` and a typed
  iterator result. This describes loop behavior without binding
  the signature name as a method. A typed iterator supplies its own
  item type. Otherwise prefer the view, then the local signature,
  then a discovered `__iter__` returning a known iterator. Keep
  `PyObject` when the result is uncertain. A `getitem` signature
  or an ordinary method declaration does not change iteration.
- Apply the same rules to `for`, each comprehension clause and a
  Goo `iter` adapter returning a Python object. Evaluate the source
  once and obtain the iterator once, using Python's usual protocol.
  Check each item after testing for exhaustion and before binding
  the pattern or running a guard. Preserve the original exceptions,
  live object identity, ordinary `None` items, captures and Python
  sequence fallback. Avoid prefetch, copying and length queries.
  A `break`, return or error makes no additional request.
- Passing an iterator to Python keeps the same reference. Code
  consuming it in Python controls its own reads. The item checks
  apply when Goo iterates. Both Python hosts use these rules.
  Wasm still rejects Python imports.

## Alternatives and costs

A check such as `block$Layer` inside the body can handle a single
loop. A signature shares the type with callers and comprehensions.
Converting the entire stream to a list would consume a generator,
lose early exit and make an unbounded source unusable. Checking
each value costs work proportional to the items actually requested.

## Compatibility

An annotated generator may now expose a bad argument, stale item
type or different overload selection. Use a `PyObject` receiver to
keep dynamic behavior. The iterator carries the original reference
across both Python boundaries. No wheel format change is needed.

## Verification

Run the guide and test direct and inherited annotations, visibility,
aliases, conflicting protocols, lazy checks, early exit, resumption,
tuple bindings, captured values, live updates and exceptions. Compare
a loop over a PyTorch transformer with the original encoder. Check
the parameter names, identities, hooks, outputs and gradients on
both Python targets.

## Open questions

Asynchronous iteration, general Python generics, `Iterable[T]`,
`Generator[Y, S, R]` and inference from a separate `__next__`
method are separate decisions.

## Decision and evidence

Implemented after local discussion and Codex self-review. The
[loop checker](../src/check/calls/iteration.rs) obtains one iterator
and tests for exhaustion before checking any item. The resolver
keeps the iterator protocol independent of indexing. A mapping test
uses string keys and class-valued subscripts to verify the difference.

[Client tests](../tests/cli/python_iterators.rs) cover aliases, views,
stubs, inherited generators, captures, guards, callbacks, resumption,
invalid items, producer errors and forwarding an untouched cursor.
The [PyTorch comparison](../tests/fixtures/torch_iterators.py) ran the
[documented loop](../docs/python.md#keep-python-iterator-items-typed)
over a three-block encoder with and without installed source metadata.
It checked named parameter identity, hook order, live replacement
and exact outputs and gradients in FP32 and FP64 on both hosts.
Review also isolated compiled test modules and checked each import
path so a previous extension cannot shadow a bytecode build.
