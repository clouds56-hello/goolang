# RFC 0274 · Keep Python item types through iter and next

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Iterator items](0270-python-iterator-items.md), [TypedDict.get](0272-python-typed-dict-get.md), [Iterable items](0273-python-iterable-items.md)

## Problem

A training client can inspect the first batch before deciding how
to consume the rest. Calling Python's `iter` and `next` with an
`Iterable<Batch>` currently loses the item type at both calls. That
makes `batch["labels"]` dynamic even though the same read in a loop
uses the original Python field declaration.

## Guide

Ask Python for one cursor, take an optional first value and pass
the rest to a loop. A default handles exhaustion explicitly.

```rust
use python::builtins as py;
use python::collections::abc::Iterable;

fn main() {
  let rows = py::list([3, 5, 7])$Iterable<int>;
  let cursor = py::iter(rows);
  let head = py::next(cursor, None);
  if head is None { return; }
  println(head + 1n);
  println([n + 1n for n in cursor]);
  println(py::next(cursor, -1) + 1n);
}
```

```text
4
[6, 8]
0
```

`let head: int = py::next(cursor, None);` fails. The result can
be `None`, so the caller must handle that case. Without a default,
`py::next(cursor)` has type `int` and propagates `StopIteration`
when the cursor is exhausted.

## Rules

- Recognize direct Python imports of `builtins.iter` and
  `builtins.next`, including aliases and qualified names. Respect
  lexical shadowing, explicit `#[pyi]` declarations and discovered
  signatures. Preserve ordinary calls through stored references,
  unrelated functions, methods, argument expansion and keywords.
- For one positional argument to `iter`, use the same known Python
  item type `T` as a loop. This includes `Iterable<T>`, `Iterator<T>`,
  declared iteration protocols and discovered Python iterators.
  Check the returned cursor as `Iterator<T>`. Keep other sources
  and the callable plus sentinel form dynamic.
- For `next` with a known `Iterator<T>`, check the returned item
  as `T`. Leave calls on a general iterable or an untyped object
  dynamic. Never obtain a new cursor on the caller's behalf.
- With a second positional argument of type `D`, check the result
  as `T | D` using [the same default rules](0272-python-typed-dict-get.md#rules)
  as `TypedDict.get`. Widen a Goo `i32` default to Python `int`.
  Keep ambiguous unions, mutable snapshots and unknown defaults
  dynamic. Check only what Python returns. If `None` is the
  default, a yielded `None` produces the same result as exhaustion.
- Use the same evidence during overload selection and checking.
  Evaluate the actual Python callable and arguments once in the
  usual order. A default runs even on a hit. Do not prefetch,
  ask for a length, call `iter` again, or catch a producer error.
  Keep the original Python values and exception identities.
- Use the same rules on both Python hosts. Wasm still rejects
  Python imports. Ordinary Goo `iter` and `next` methods are
  unaffected.

## Alternatives and costs

A `for` loop that returns immediately works for many sources, but
it requests an iterator each time. A producer with an observable
`__iter__` can distinguish that from several `next` calls. A Goo
wrapper could emulate exhaustion with a private marker but would
then have to reproduce Python's evaluation and exception rules.
Keeping the calls in Python needs only a check of each result.

## Compatibility

The inferred cursor or item can select a more specific overload or
expose a stale declaration. Use an untyped Python reference when
dynamic behavior is required. Code using Python object sentinels
can keep testing identity. No new syntax or runtime format is needed.

## Verification

Run the example and rejected case, then test direct imports, shadowing,
explicit signatures, optional and union defaults, errors, lookup
order, no extra reads and lazy references on both hosts. Compare
reading one real PyTorch batch and resuming the same cursor with an
uninterrupted pass. Verify tensor identity and gradients.

## Open questions

Numbered batches and parallel streams through `enumerate` and `zip`
are separate decisions.

## Decision and evidence

Implemented after local discussion and Codex self-review. Before
the change the guide's rejected binding reported `PyObject`. It now
reports `int | None`. The [resolver](../src/resolve/pyi.rs) shares
item lookup with loops and the [default rule](../src/types/python.rs)
with `TypedDict.get`. A discovered signature takes precedence. Both
targets still invoke the Python object once.

[Client tests](../tests/cli/python_cursor_calls.rs) exercise aliases,
views, local declarations, unrelated imports, shadowing, overload
selection and the [first-item example](../docs/python.md#read-one-item-with-iter-and-next).
A [recording cursor](../tests/fixtures/cursor_calls.py) covers
argument order, exhaustion and exception identity. The
[PyTorch test](../tests/fixtures/predictor_mixed.py) reads a batch
in Goo, checks the original tensor references and continues with
the same cursor. Both Python hosts matched an uninterrupted pass
in FP32 and FP64, including exact logits, gradients and AdamW
updates. A malformed batch left the next valid one available.
