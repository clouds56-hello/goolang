# RFC 0085 · Counting and locating equal items

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Ranges](0011-ranges-and-buffers.md), [Structural equality](0024-value-equality.md), [Direct queries](0036-direct-queries.md), [Iterable search](0042-iterable-search.md), [Search bounds](0052-search-bounds.md), [Sampling](0076-step-by.md), [Uniform calls](0083-uniform-calls.md)

## Problem

A bus schedule may list the same stop several times. The reader needs the number of visits and the first position of a return visit. Filtering builds a list just to count its rows. Searching a slice with a predicate gives an index relative to that slice. Text and binary sequences already provide `count` and `index` with optional search bounds.

## Guide

```rust
fn main() {
  let stops = ["bay", "hill", "bay", "bay"];
  println(stops.count("bay"), index(stops, "bay", 1));
  println(count(stops, "bay", -2), stops.index("hill", None, 2));
  let route = range(20, -1, -3);
  println(route.index(8), route.count(9));
  println(route.reversed().step_by(2).index(8));
  println(stops.position(name => name == "lake"));
}
```

```text
3 2
2 1
4 0
1
Option::None
```

Searching from position 1 skips the first visit to the bay. The next visit is at position 2 in `stops`. The last two stops are both `"bay"`. The route visits `20, 17, 14, 11, 8, 5, 2`. Reading every second value from the end gives `2, 8, 14, 20`.

Use `index` for a required match. Calling `stops.index("lake")` fails at runtime. Use `position` with a predicate for an optional answer. A call such as `stops.count(7)` fails during checking because the language cannot compare a string with an integer.

## Rules

- Support `xs.count(value, start, end)` and `xs.index(value, start, end)` on a list or range. Both return `i32`. Both bounds are optional. Follow uniform call lookup in `count(xs, value)` and `index(xs, value)` too. A method takes precedence, followed by the lexical binding or declaration and the prelude.
- Evaluate the receiver, value and supplied bounds once, from left to right, before comparing any items. A return, propagation or other early exit skips subsequent work. Even an empty input evaluates its arguments.
- Each bound is an `i32` or `None`. The defaults are zero and the sequence length. A negative position counts from the end. Clamp the positions to the sequence, include the start and exclude the end. An end at or before the start gives no matches. Preserve the receiver's zero-based positions when bounds are supplied.
- Compare an item with `value` by the same rules as list membership. Check comparability even when no items can match. A concrete element type can fill in missing information in a search value such as `[]` or `Option::None`. A known search value can type an empty input literal. Keep the existing numeric comparison and union tag rules. A NaN does not equal itself.
- Count every equal item. Return the first equal position from `index` and fail if no item matches. An equal row counts once, regardless of its number of fields.
- An unsaved traversal such as `zip(xs, ys)`, `xs.enumerate()`, `xs.reversed()` or `xs.step_by(k)` has the search behavior of its resulting list. Use positions in that traversal, including after a slice or a reversal. Do not create the intermediate list. For a range, locate a candidate arithmetically, including through windows, reversals and sampling. The work is independent of the number of integers in the range.
- Text, byte strings, byte arrays and views retain their pattern searches. For example, `"aaaa".count("aa")` returns 2 and `["aaaa"].count("aa")` returns 0.

## Alternatives and costs

`xs.position(x => x == value)` already handles an optional search. A fold can count matches without an intermediate list. Both spellings ask the reader to reconstruct the operation and visit a potentially large range. Native container methods could shortcut a comparison by object identity, which would change results for a shared NaN. Use the existing type-directed equality operations for ordinary rows. A range can contain at most one match, so its search can use the original position and the traversal's stride.

## Compatibility

These names are already in the prelude. Existing user functions, imports, stored callables, receiver methods and text searches keep their lookup rules. Allow optional bounds on both queries for consistency with Goolang's text and binary searches. No source migration or host layout change is required.

## Verification

Run the guide and rejected examples. Cover negative and extreme bounds, misses, empty inputs, numeric comparisons, nested collections, enum and union tags, callback values, source order, early exits and explicit imports. Compare direct and saved traversal queries. Use very large ranges with either sign of the step and with differences that exceed `i32`. Check Wasm and all three Python formats under both compiler profiles.

## Open questions

Heterogeneous tuple search and additional predicate operations are separate design choices.

## Decision and evidence

Choose the same spellings for patterns and individual values. Use [Goolang equality](../src/check/equality.rs) for individual rows so a list of records or a shared NaN keeps the behavior of membership. The [checker](../src/check/calls/values.rs) resolves a computed key once when a list literal needs its type, then emits the receiver's instructions first. A range search works in source positions to avoid overflowing the difference between distant elements. The [test suite](../tests/conformance/value_search.rs) exercises large ranges, reversed Unicode traversals, closures, receiver priority and computed keys.

A missing required match traps on Wasm and raises `ValueError` on CPython. The [Wasm tests](../tests/wasm.rs) and [CPython tests](../tests/python.rs) use the same [exported functions](../tests/fixtures/value_search.goo). Rust clients matching every IR variant should handle `Inst::RequirePosition` and `Sequence::RangePosition`. The [order tests](../tests/order.rs) compare application and test binaries for both call forms with imports, unused sibling names and file permutations. An independent model compared 200,704 counts and 25,619 successful position queries across 49 sequence expressions on five hosts.
