# RFC 0084 · Slice assignment

**Status** Proposed
**Opened** 2026-12-17
**Related work** [Managed values](0008-managed-values.md), [Ranges and buffers](0011-ranges-and-buffers.md), [Scalar limits](0012-scalar-expansion.md), [Byte literals](0014-contextual-byte-literals.md), [List operators](0048-list-operators.md), [Indexed updates](0080-indexed-updates.md), [Uniform calls](0083-uniform-calls.md)

## Problem

Editing a contiguous region currently requires building a prefix, a replacement and a suffix, then joining them. Inserting at a computed position requires saving it or writing it twice. A single assignment can evaluate each supplied bound once and express insertion, deletion and replacement with the same rules.

## Guide

```rust
fn main() {
  let mut data: bytearray = b"goo";
  let before = data.memoryview();
  data[1..] = b"old";
  data[4..4] = b"!";
  println(before.decode(), data.decode());

  let mut stops = ["north", "south"];
  stops[1..1] = ["east", "west"];
  stops[..1] = [];
  println(stops);
}
```

```text
goo gold!
["east", "west", "south"]
```

An empty interval inserts at that position. An empty replacement deletes the interval. Omit both bounds to replace everything. In `data[1..] = b"old";`, the first byte survives and the other two give way to three new bytes. The view still refers to the old array.

Use a mutable local. For example, `let mut data = b"goo"; data[..] = b"ok";` fails because `data` has type `bytes`. Supply the `bytearray` annotation shown above. Assigning to a view, a string, a dictionary or a range also fails.

## Rules

- Accept `name[start..end] = replacement;` on a `let mut` list or byte array. Both bounds are optional. The destination must be a local variable. Disallow nested updates and compound operators on slices. Existing element assignments and slice expressions keep their rules.
- For a list of `T`, check the replacement with expected type `[T]`. This supplies context for `[]`, closures and nested literals. Copy the outer list, sharing the retained and inserted values.
- For a `bytearray`, accept `bytes`, `bytearray` or `memoryview`. A view contributes only its visible bytes. An ordinary byte literal works directly. Use `bytearray(values)` to convert a sequence of integers explicitly.
- Read the original collection, then evaluate the supplied start bound, end bound and replacement once each, from left to right. The replacement may use the original collection or overlap the destination. A side effect that rebinds the local is visible to subsequent expressions. The pending write uses the original collection. An early exit skips the write.
- Supplied bounds have type `i32`. Use zero for an omitted start and the original collection length for an omitted end. As for plain indexed assignment, check the write after the replacement runs. Require `0 <= start <= end <= length`. Reject negative, reversed or out-of-range intervals without clipping.
- Rebind the local to the original prefix before `start`, followed by the replacement, then the original suffix from `end`. The new length may differ. Check the final size before constructing the result. Byte arrays have the [16 MiB limit](0012-scalar-expansion.md). Lists use the ordinary signed 32-bit length and available host memory, as for concatenation.
- Earlier bindings, captures, views and caller inputs retain their values. Both targets keep the existing layouts. The Wasm collector traces nested list elements and treats raw buffers as atomic. CPython can update a fresh list or byte array through a native slice.

## Alternatives and costs

Expanding the expression to two slices and concatenations needs extra allocations. The Wasm runtime can copy the three segments into one allocation. The CPython emitter can copy the original container and update that copy with a native slice. Repeated edits of a large collection still cost a copy per update.

Python clips slice bounds. Goolang already checks reads strictly, so the same bounds select the same elements for a read or a write. Restricting replacement to the old length would remove insertion and deletion. Compound updates would need an additional rule about when to read the interval. They remain outside this design.

## Compatibility

The new statements were previously rejected. Add `StmtKind::AssignSlice` for Rust consumers of the syntax tree and new sequence operations for the two targets. Existing names, value layouts, dependency interfaces and order-independent package compilation stay unchanged.

## Verification

Exercise the guide, empty and overlapping replacements, contextual lists, generic functions, shared views and closures, nested loop exits, source order, exact size limits and malformed code. Compare both targets with an independent model, test native host inputs and outputs, permute declarations and reproduce the example artifacts.
