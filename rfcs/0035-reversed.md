# RFC 0035 · Reversed traversal

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Ranges and buffers](0011-ranges-and-buffers.md), [traversal](0030-enumerate-zip.md), [sorting](0034-stable-sorting.md)

## Problem

Reading the latest items first is easy to express with a descending range when the input is a list. A string needs a Unicode cursor. A zip with unequal inputs needs the last complete row. A loop looking for one value at the end of a large range should be able to stop after a single step.

## Guide

```rust
fn main() {
  let labels = "a海🌙d";
  println(labels.reversed());
  println(reversed(zip(labels, [7, 8])));
  println(zip(reversed(labels), [7, 8]));
  println([f"{n}={c}" for (n, c) in "abc".enumerate(1).reversed()]);
  for n in range(2147483647) |> reversed {
    println(n);
    break;
  }
}
```

This prints

```text
["d", "🌙", "海", "a"]
[("海", 8), ("a", 7)]
[("d", 7), ("🌙", 8)]
["3=c", "2=b", "1=a"]
2147483646
```

`let s: str = reversed("cat");` fails because the result is a list of characters. Use `"".join(reversed("cat"))` to obtain `"tac"`.

## Rules

- `reversed(input)` returns `[T]` for any input with `for` element type `T`. Use ordinary list context for an empty list, for example `let xs: [i32] = reversed([]);`. Accept function, receiver and pipe syntax. Preserve user declarations and callable fields.
- Visit each element in exactly the opposite order to forward iteration. Dictionary keys run in reverse insertion order, set members in descending order. Strings reverse Unicode scalars, including combining marks as individual elements. Binary inputs reverse raw octets. Earlier snapshots and original values remain unchanged.
- Reverse complete rows when applied to `zip`. First truncate every input to the length of the shortest one. Reversing a zip input instead starts at that input's own end. Reversing an enumeration preserves its assigned indexes, including `i32` wraparound. Enumerating a reversal assigns fresh ascending indexes.
- Run input expressions exactly once in ordinary source order. A stored list can be visited repeatedly. Direct loops, comprehensions and composed traversals can read rows on demand without constructing the reversed list. A loop transfer always advances or exits all affected cursors together. No per-item scan from the beginning of a string is required.
- Use normal list type and size limits. Reject extra or missing inputs and non-iterables. The operations introduce no new public data representation.

## Alternatives and costs

A reversed copy works for many small lists but can exhaust memory before an early return. A mutable iterator needs separate rules for copying and repeated reads. Keeping the list result and using the existing traversal planner permits efficient direct use. A reversed truncated text input may require one additional scan to locate a boundary in UTF-8.

## Compatibility

The built-in follows existing name resolution and snapshot conventions. Sorting in descending order preserves the order of tied keys. Reversing an already sorted list reverses those ties too.

## Verification

Check the guide, forward and reverse zip combinations, nested reversal, overflowing enumeration indexes, combining sequences, early loop exits, captures, snapshot order, empty context, diagnostics and large ranges. Compare composed traversals with explicitly materialized lists. Check host collection, package permutations, both Wasm engines and all Python bytecode versions.

## Decision and evidence

Retain the list result so saved values can be reused. Reverse each input at the point where the programmer placed `reversed`. The [traversal planner](../src/check/traversal.rs) carries this choice through index assignment and the boundary of a truncated string. The [execution tests](../tests/conformance/ordering.rs) compare direct traversal with saved lists at each boundary and check order, captures and side effects. The [host tests for Wasm](../tests/wasm.rs) and [Python](../tests/python.rs) check early returns from a range of 2,147,483,647 elements and retain 100,000 individual characters across collection.
