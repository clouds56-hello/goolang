# RFC 0034 · Stable sorting

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Comprehensions](0023-comprehensions.md), [traversal](0030-enumerate-zip.md), [selecting extrema](0033-extrema.md)

## Problem

A leaderboard needs a descending order by score. Tied players should keep their order of registration. Reversing an ascending list reverses ties too. Comparing full records can also make unrelated fields influence the result.

## Guide

```rust
struct Entry { name: str, score: i32 }

fn main() {
  let entries = [
    Entry { name: "Jo", score: 2 },
    Entry { name: "Lin", score: 5 },
    Entry { name: "Ada", score: 5 },
  ];
  let ranked = entries.sorted_by(e => e.score, true);
  println([e.name for e in ranked]);
  println(entries[0].name, sorted("茶ab"));
  println(range(4) |> sorted(true));
}
```

This prints

```text
["Lin", "Ada", "Jo"]
Jo ["a", "b", "茶"]
[3, 2, 1, 0]
```

`entries.sorted()` fails because `Entry` does not define a natural order. Use `entries.sorted_by(e => e.name)` to compare names, or `entries.sorted_by(e => e.score)` to compare scores.

## Rules

- `sorted(input)` returns a list in ascending order. `sorted(input, true)` selects descending order. `sorted_by(input, key)` orders by a function `(T) => K`. Its optional third argument is the same reverse flag. A reverse flag must have type `bool`.
- Both operations accept all `for` inputs, including dictionaries by key, Unicode text by scalar, binary data by octet and nested traversals. The result type is `[T]` for an element of type `T`. A unique expected list type can provide the element type of a list literal. Empty inputs yield an empty list.
- Use the order of [RFC 0033](0033-extrema.md). Keep equal keys in input order in both directions, including opposite signs of zero. Return the original elements. Never modify the input, sort the payload as a tie-breaker or require the payload to have an order when a key is supplied.
- Evaluate each argument expression once from left to right. Then evaluate keys once per item in iteration order. Reject NaN on encountering it, before visiting the next item. A singleton still requires a valid key. Reject incorrect arity, callback types and unsupported key types at compile time.
- Receiver calls and pipes follow ordinary function resolution. Preserve callable fields, declared functions, captured snapshots and public type layouts. Honor the language's existing list and memory limits.

## Alternatives and costs

Sorting the original list would change shared values. A comparison function could express more relations but could repeat expensive work or callback effects. A key function permits linear key evaluation, a stable comparison sort and a result that shares the original elements. Keyed sorting needs auxiliary storage proportional to the number of rows.

## Compatibility

No new syntax, types or host entry points are required. Previously declared functions and callable record fields keep their meanings. The optional direction flag gives a stable descending order with the language's existing positional calls.

## Verification

Test both directions with repeated keys, signed zero, large integers, leading and trailing equal runs, Unicode, dictionaries, sets, byte arrays and views, call effects, generic records, closures, invalid keys, empty inputs and saved snapshots. Compare with a separate stable ordering reference. Check public host calls, GC, package permutations, binary reproducibility and all supported targets.

## Decision and evidence

Keep sorted values in ordinary lists and use the same order as selection. The [execution tests](../tests/conformance/ordering.rs) compare stable order in both directions with a Rust reference and check callbacks, signed zero, Unicode, snapshots and large constant tables. The [Wasm tests](../tests/wasm.rs) sort 20,000 rows and bound memory for repeated 64 KiB keys. The [Python tests](../tests/python.rs) compare with native stable sorting on host lists. Both retain input order within each group. The [leaderboard](../examples/leaderboard.goo) demonstrates the combination of `max`, `if let`, `sorted_by` and `enumerate`.
