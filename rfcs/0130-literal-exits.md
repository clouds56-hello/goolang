# RFC 0130 · Type evidence across exits in literals

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Related literals](0029-related-literals.md), [Loop expressions](0064-loop-expressions.md), [Literal selection](0106-literal-selection.md), [Tuple sequences](0114-tuple-sequences.md)

## Problem

In `[1, { return [7]; }, 3]` the middle expression always leaves the function. The checker currently uses its internal never type as the element type for the next item. This can produce `expected !, found i32` even with a complete annotation. An exit in the last position can have the opposite effect and hide a real error in a later index or lookup.

## Guide

```rust
fn read(n: i32) -> i32 {
  println("read", n);
  n
}

fn collect() -> [i32] {
  [read(1), { return [7]; }, read(3)]
}

fn main() {
  println(collect());
}
```

```text
read 1
[7]
```

The call `read(3)` is checked but never runs. Changing it to `"three"` is an error because the list requires `i32` elements. Keep the call or write `3` to supply an integer.

## Rules

- A literal item that always exits supplies no element type. Examples include blocks ending in `return`, `break` or `continue`. A conditional with one path that yields a value still contributes the type of that value.
- For lists and sets, keep the existing annotation or the type inferred from other entries. When checking a dictionary, handle keys and values separately. A key that exits requires no ordering operation. Each key that produces a value still has to be orderable. If every set member or dictionary key exits and the key type is unknown, request an annotation.
- A tuple field has a separate position. Retain the expected type of an exiting field when one is available. Continue checking the other fields against their own types. Without a field type, preserve the existing handling of an exiting tuple field under [RFC 0114](0114-tuple-sequences.md).
- Apply [RFC 0106](0106-literal-selection.md) to the first element or dictionary value that can supply a type. In `let n: int = [{ return 7; }, 2][0];` the result can still supply the width of `2`. The usual restrictions on selecting a literal through unrelated calls or ambiguous unions remain.
- Check the complete literal in source order and report errors in later entries. An exit alone cannot justify inferring an arbitrary concrete type. No new default is provided for an empty collection.
- Runtime evaluation follows source order on Python and Wasm. A dictionary evaluates a key before its value. An exit skips all later work and keeps earlier effects. Preserve the ordinary checks for statements after a direct exit. This change only concerns how a literal determines its component types.

## Alternatives and costs

Treating the entire literal as an expression of the never type would discard the shape needed by a surrounding call or lookup. Skipping later entries would also lose errors that ordinary static checking should catch. Retaining type evidence needs only one current type for each independent component. The first value can require contextual checking after any number of initial exits.

## Compatibility

This corrects both false rejections and false acceptances. For example, inside a loop, `let n: i32 = [false, false, { continue; }][0];` previously passed because the final item hid the type of the first two. The same issue affected dictionary values. Use `bool` for that result or supply integer entries. A later statement after a lookup can also lose a spurious unreachable-code diagnostic when the checker no longer assigns the never type to the selected element. No syntax or host layout changes.

## Verification

Cover leading, middle, trailing and repeated exits. Test key and value order, tuple fields, result annotations, empty groups, typed selections and loops. Reject genuine type mismatches and unknown names after exits. Compare earlier diagnostics and binaries, then run accepted cases on all supported hosts.

## Open questions

More general analysis of unreachable code inside composite expressions is outside this correction.

## Decision and evidence

Use the same type evidence as the entries that can produce values. The [execution tests](../tests/conformance/literal_exits.rs) cover the guide, source order and loops, and the [checker tests](../tests/check.rs) check diagnostics on later items and incompatible selections.

Among 23,114 generated literal programs the prototype accepted 8,049 additional cases and rejected 160 previously accepted mismatches. Removing the exit reproduced every one of those type errors on the previous compiler. All 14,211 cases accepted by the prototype ran with both boolean inputs on CPython 3.12, 3.13, 3.14 and both Wasm hosts. An additional 86,400 call and scope controls retained their earlier results.
