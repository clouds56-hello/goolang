# RFC 0177 · Lazy flat_map

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Flattening](0129-flatten.md), [standard library](0140-standard-library.md), [lazy iteration](0156-lazy-iteration.md), [contextual callbacks](0134-contextual-callbacks.md)

## Problem

A tokenizer can produce zero, one or many IDs for a document. Training
often needs just a prefix of a stream. Collecting every document's
tokens before the next step can run out of memory or keep reading
after the caller has enough data. A nested comprehension already
expresses the order we want, but collects its result.

## Guide

Import `cursor` to turn ordinary sequences into lazy sources. The
same import lets `flat_map` advance through each byte string or list
returned by its callback.

```rust
use std::iter::cursor;

fn main() {
  let lines = ["go", "", "海", "next"];
  let tokens = lines.cursor().flat_map(line => line.encode());
  println([id for id in tokens.take(5)]);
  let groups = range(2147483647).cursor().flat_map(n => [n, n]);
  println([x for x in groups.take(3)]);
}
```

```text
[103, 111, 230, 181, 183]
[0, 0, 1]
```

The empty line contributes no IDs. The first consumer stops at the
end of `"海"` and never calls the tokenizer on `"next"`. The second
stops partway through the second pair. A callback like `n => n + 1`
has no group to visit. Use `map` for one output per input or
`n => [n + 1]` to return a list.

## Rules

- Add `cursor` overloads in `std::iter` for lists, ranges, strings,
  `bytes`, `bytearray` and `memoryview`. Each produces an `Iter<i32, T>`
  over a snapshot with the same item type, order and contents as a
  `for` loop. Text yields one Unicode scalar at a time. Binary sources
  yield `i32` octets. An `Iter` supplies its own identity `cursor` method.
- Add an `Iter<S, T>` receiver method `flat_map` accepting a transform
  `(T) => G` and a contextual callback `using cursor: (G) => Iter<I, U>`.
  Its result is `Iter<GroupState<S, I, U>, U>`. The state alias stores
  the outer state and an optional current group cursor. Ordinary Goo
  inference and visibility apply. A group's receiver method has priority
  over a free adapter in the caller's lexical scope. An explicit
  `cursor: pair => list(pair).cursor()` works for a homogeneous tuple.
  A user type can supply an `Iter` through `unfold`.
- Evaluate the source and callback expressions once at construction in
  ordinary call order. Do not advance the source yet. On demand, finish
  the current group before advancing the outer cursor. For each new
  outer item call the transform once and then the adapter once. Skip
  empty groups without recursion. Propagate failures when reached.
  A prefix, `break`, early return or other exit never requests the next
  group or an extra item. `take(0)` calls neither callback.
- A compact range needs no list. The operation keeps the current outer
  cursor and at most one active group. The source, transform, adapter
  and consumer may themselves allocate. For text, the adapter can keep
  a UTF-8 buffer and advance by scalar width. Reusing a saved cursor
  follows the [usual rules for effects](0156-lazy-iteration.md#rules).
- A stream has no fixed total size. The existing limits on a returned
  collection such as a repeated list apply when the callback builds it.
  They can fail even if the consumer wants just one more item.
  A consumer that collects items follows its own allocation rules.
  In particular a comprehension has no `flatten` size check.
- Leave the list function `std::iter::flat_map` unchanged. Its nested
  comprehension visits each returned list before the next callback.
  In `xs.map(f).flatten()`, `map` finishes all callbacks first. Then
  `flatten` checks its 4,194,304-element limit before allocating
  fixed-width rows or appending each variable-width group. Neither
  operation is rewritten into a cursor chain.

## Alternatives and costs

A proposed compiler built-in could infer any built-in iterable and
preallocate fixed-width results. It would add a new prelude name and
different failure points for fixed and variable widths. The list
function and cursor method cover eager lists and streamed groups with
ordinary library code. Nested loops remain useful for direct traversals
such as `zip` and `pairwise`. Their compact internal traversal is
available to the loop. Passing the result as a function argument
materializes it first. Use `take` on the traversal first when appropriate.

A cursor can allocate state, options and tuples per element. When the
whole group is needed, the [packed training
windows](0168-byte-windows.md) avoid that overhead for individual bytes.

## Compatibility

Keep the prelude, package scope, iteration protocol and target interfaces
unchanged. As for any new method, an explicit `Iter` receiver can take
priority over a caller's same-named free function. Use a qualified call
for that function. All targets use the same Goo implementation.

## Verification

Compare output and callback traces with nested loops, comprehensions and
eager `map` followed by `flatten`. Check typed and inferred callbacks,
custom and empty groups, nested tuple patterns, lexical imports, methods,
private adapters, ambiguity, compact ranges and Unicode. Cover both sides
of the eager size boundary, snapshots and retained closures under
collection. Check package order and compiler limits, both profiles,
Wasm with Bun and Node, native Linux, and CPython 3.12 through 3.14.

## Open questions

A cursor over a fused traversal or a fallible tokenizer with early error
propagation could use a separate adapter. Neither is needed to advance
through one ordinary group at a time.

## Decision and evidence

Keep the [implementation in Goo](../std/src/iter.goo). The generic
cursor protocol and a contextual group adapter supply the needed
types and early termination. The existing list function still
handles eager list inputs. No compiler intrinsic or prelude entry
is needed. See the [guide](../docs/standard_library.md#expand-a-stream-of-groups)
and [token preview](../examples/token_prefix.goo).

[Execution tests](../tests/conformance/lazy_flat_map.rs) cover
evaluation order, retained closures, large compact ranges, user
adapters and stopping inside an infinite group. [File tests](../tests/cli/lines.rs)
exercise early termination and UTF-8 errors. [Package checks](../tests/packages/standard.rs)
cover lexical resolution, privacy and ambiguous types.
[IR checks](../tests/check.rs) confirm that the range example uses
no intermediate lists. [Order tests](../tests/order.rs) compare
direct and dot calls with reversed files and declarations.

Each of six hosts matched 32,768 generated comparisons against eager
and nested traversals. A cursor passed the 4,194,304-item boundary,
while fixed and variable groups collected with `map` followed by
`flatten` finished their callbacks and then failed when oversized.
All 545 pre-existing example binaries were unchanged.
