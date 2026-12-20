# RFC 0205 · Iterate over Python objects

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Loop sources](0131-loop-sources.md), [Python objects](0141-python-imports.md), [lazy iteration](0156-lazy-iteration.md), [typed Python bindings](0165-typed-python-bindings.md)

## Problem

A training loop should consume exactly the batches a Python loader
produces. Indexing requires random access. Manually calling `next`
requires a way to distinguish the last batch from exhaustion, and
collecting the entire loader first can consume all available memory.

## Guide

A Python iterator can resume at the next item after an early exit.

```rust
use python::{PyObject, builtins as py};

fn first(rows: PyObject) -> int {
  for row in rows { return int(row); }
  0n
}

fn main() {
  let rows = py::iter([10, 20, 30, 40]);
  println(first(rows));
  println([int(row) for row in rows if int(row) > 20]);
  println(first(rows));
}
```

```text
10
[30, 40]
0
```

A batch has type `PyObject` even when the loader yields pairs.
The pattern `for (inputs, labels) in loader` requires a statically
known pair and fails. Use `for batch in loader` with `batch[0]` and
`batch[1]`, or check the structure in a typed binding.

## Rules

- Treat a `PyObject`, including a type alias, as a built-in source
  for `for` statements and comprehension clauses. As with a list,
  a lexical `iter` cannot override its behavior. The source is
  evaluated once each time control enters the loop.
- A Goo `iter` adapter can also return a `PyObject`. Keep the
  [existing priority](0156-lazy-iteration.md#rules) for a receiver,
  direct cursor and lexical adapter. Select a Goo adapter at most
  once. Its Python result uses the same rules as a direct source.
- Obtain the Python iterator once, using the synchronous iteration
  protocol. This includes the Python sequence fallback. A type that
  cannot provide an iterator fails at runtime. Request one value at
  a time without a length query, lookahead, copying or prefetching
  by Goo. A loader may itself start workers or prefetch.
- Only exhaustion while advancing ends the loop normally. Each item
  is a `PyObject` with its original identity, including Python `None`.
  Do not test the item's truth value or equality. Keep ordinary
  lexical bindings, fresh per-iteration captures and guard order.
  Collecting results in a comprehension still consumes memory and
  follows the usual collection limits. Use a loop with a stopping
  condition for an unbounded producer.
- A `continue` requests another value. A `break`, return, propagated
  error or exception makes no further request. Leave cleanup to the
  owner of the source. Goo does not call `close` or rewind an iterator.
  Use `with` for a resource that needs deterministic cleanup.
  Reentering a loop obtains another iterator from the source, which
  may return itself with its current position.
- Propagate Python errors from obtaining or advancing the iterator,
  and from the body, through the usual context and exception handling.
  A `StopIteration` raised by the body or by the call to obtain an
  iterator is an error. It does not signal exhaustion of this loop.
- Keep explicit conversions and the existing rules for typed Goo
  collections. A `PyObject` does not acquire a static length, element
  type for `sum` or other collection operations, or implicit structure
  for unpacking. A Python dictionary yields Python keys in its own
  order. Iterating PyTorch tensors keeps their gradient history.

## Alternatives and costs

A binding to `next` returning `Result` is useful when an application
must inspect each exception. It requires handling exhaustion at every
call site. A typed binding returning a Goo list can check every item in
advance at the cost of materialization. Direct iteration retains the
cost of Python dispatch per item. For training, yield batches.

## Compatibility

Only CPython bytecode, hosted native Linux and extensions have access
to Python objects. Wasm still rejects Python imports. Existing Goo
sequences, cursors, package lookup and public calling conventions
keep their behavior.

## Verification

Exercise all three supported CPython versions and both Python hosts
with custom sources, empty and infinite inputs, generators, errors,
early exits, nested loops, captured values, callbacks, garbage
collection and protocol priority. Compare a Goo loop over a real
PyTorch loader with independent optimizer updates including a partial
last batch. Check fresh installations and portable example builds.

## Open questions

Asynchronous iteration and checked per-item unpacking need separate
designs.

## Decision and evidence

Implemented synchronous Python loop sources in the [checker](../src/check/calls/iteration.rs)
using one iterator per loop. CPython bytecode compares the result of
`next` against a fresh private marker by identity. Native code checks
`PyIter_Next` for an error before treating a null result as exhaustion.

[Host tests](../tests/fixtures/python_iteration.py) verified lazy requests,
resource handling, exception identity, reentry, captures and recovery
on both Python hosts with CPython 3.12, 3.13 and 3.14.
The [sample](../workloads/learn_records/src/main.goo) learns all four
training answers using batches of three and one. In fresh installations
the [independent comparison](../tests/loader_iteration.py) matched all
gradients, weights and optimizer state at each of twelve CPU updates
including partial batches, raw records and byte-pair tokens.
