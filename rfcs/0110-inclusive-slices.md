# RFC 0110 · Inclusive slice bounds

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Ranges and buffers](0011-ranges-and-buffers.md), [Sequence windows](0039-sequence-windows.md), [Integer range patterns](0073-integer-range-patterns.md), [Slice assignment](0084-slice-assignment.md), [Selection types](0106-literal-selection.md)

## Problem

A route planner knows the positions of the first and last stops a passenger visits. Printing the intervening stops uses `for i in first..=last`. Taking the corresponding list requires `stops[first..last + 1]`. This repeats the endpoint adjustment every time a caller needs a slice. Computing the exclusive end also risks wrapping an unchecked `i32`.

## Guide

```rust
fn main() {
  let stops = ["Quay", "Hill", "Park", "Jetty"];
  let last = 2;
  println(stops[1..=last], stops[..=0]);
  println("A月🌙Z"[1..=2]);

  let mut data: bytearray = b"goo";
  let before = data.memoryview();
  data[1..=2] = b"old";
  println(before.decode(), data.decode());

  let tail = range(10, 0, -3)[1..=3];
  println(list(tail), tail.stop);
}
```

```text
["Hill", "Park"] ["Quay"]
月🌙
goo gold
[7, 4, 1] 0
```

Use `..=` when you know the position of the last item to include. Equal bounds select one item. Leaving out the first index starts at zero. Positions in a string count Unicode scalars. A replacement may have a different length, and an earlier view continues to see the old bytes.

For the whole sequence, write `stops[..]`. The length is one past the last index, so `stops[..=stops.len()]` fails. Write `stops[1..]` to continue through the end. Writing `stops[1..=]` is an error because `..=` needs an explicit last index.

## Rules

- Accept `sequence[first..=last]` and `sequence[..=last]` in the same places as [half-open slices](0011-ranges-and-buffers.md). The start defaults to zero. A last expression is required. Check each supplied bound as `i32`. Use the same expression grammar, lexical scope and evaluation rules as for `..`.
- Require `0 <= first <= last < length`. A negative index, reversed interval, empty input or index at or beyond the length fails. Validate the original last index before adding one. Even `2147483647` must fail without wrapping. For valid bounds, use the half-open interval from `first` through `last + 1` exclusive.
- Preserve the input type of a list, string, `bytes`, `bytearray`, `memoryview` or `range`. Count positions in iteration order, including for descending ranges and reversed traversals. Apply the usual contextual type rules to the source. A range stays compact and uses the original exclusive stop when the last element is selected. A sliced view keeps its backing buffer and read-only flag.
- A direct traversal can keep a window over the selected rows. A stored traversal slice produces the usual list. Evaluate the original input and the bounds once from left to right. Validate the interval even when a later query would visit no rows.
- Support `name[first..=last] = replacement;` and `name[..=last] = replacement;` on mutable lists and byte arrays. Follow [RFC 0084](0084-slice-assignment.md). Read the original value, evaluate bounds and replacement in order, then validate the bounds against the original length. An early exit skips pending work. Copy the original prefix, replacement and original suffix into a new value. Preserve existing aliases, captures, views, replacement types and size checks.
- Equal inclusive bounds never describe insertion. Use `xs[i..i] = more;` to insert before an item. All half-open bounds, element indexes, iteration forms and match patterns retain their existing behavior.

## Alternatives and costs

Requiring callers to add one keeps the syntax smaller but leaves the unchecked arithmetic and the difference from loop bounds. Treating an end just before the start as an empty interval makes some reversed bounds valid, including ambiguous negative endpoints. Keeping the last index within the sequence makes it possible to read the selected item directly. Empty slices remain expressible with `..`.

## Compatibility

This accepts previously rejected source. Both targets can reuse their half-open operations after the shared bounds check. No new runtime import or host layout is necessary. Rust users working with `syntax::ExprKind::Slice` and `syntax::StmtKind::AssignSlice` will need to use `SliceBounds`. Its `start` is optional. Its `end` uses `std::ops::Bound` to distinguish unbounded, excluded and included endpoints.

## Verification

Compare every interval of short inputs with an independent model. Include source and receiver side effects, returning bounds, invalid replacements, exact limits, captures through collection, byte views, Unicode text, direct traversals and extreme ranges. Exercise file order and lexical lookup. Compare existing half-open binaries against the earlier compiler and execute generated programs on Wasm and CPython.

## Decision and evidence

Use strict inclusive endpoints for reads and writes. [The checker](../src/check/sequences.rs) validates the last index before converting it to the half-open end already understood by the targets. A write evaluates its replacement first. This preserves the existing evaluation order, overflow checks and storage layouts. Negative positions, clipped endpoints and strided slices remain separate design choices.

The [repair example](../examples/repair.goo) uses both forms of inclusive slicing. [Conformance tests](../tests/conformance/inclusive_slices.rs) cover extreme ranges, computed bounds, Unicode, early exits, old aliases and size limits. [Module tests](../tests/cli/modules.rs) exercise lookup within bounds and [order tests](../tests/order.rs) compare reordered builds. The [host fixture](../tests/fixtures/inclusive_slices.goo) checks all intervals of a mixed-width string, view offsets and captured values after collection on [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs).
