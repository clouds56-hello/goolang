# RFC 0048 · List concatenation and repetition

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Managed values](0008_managed_values.md), [scalar expansion](0012_scalar_expansion.md), [contextual bytes](0014_contextual_byte_literals.md), [related literals](0029_related_literals.md)

## Problem

Strings and bytes already support `+` and `*`. Combining two lists or repeating a short pattern currently needs a loop or a comprehension. Adding one element at a time with `append` also copies each growing prefix. List operators can allocate the result once and preserve the original inputs.

## Guide

```rust
fn main() {
  let beat = ["tap", "rest"];
  let pattern = beat * 2 + ["end"];
  println(pattern);
  let mut values: [int] = [] + [2, 3];
  let saved = values;
  values += [5];
  values *= 2n;
  println(saved, values);
  let slots = [Option::None] + [Option::Some(7)];
  println(2 * slots);
  let buffers: [bytearray] = [b"goo"] * 2;
  let mut first = buffers[0];
  first[0] = 71;
  println(first, buffers[1]);
}
```

The program prints

```text
["tap", "rest", "tap", "rest", "end"]
[2, 3] [2, 3, 5, 2, 3, 5]
[Option::None, Option::Some(7), Option::None, Option::Some(7)]
bytearray(b'Goo') bytearray(b'goo')
```

Use `[1] + [2]` to combine lists or `append([1], 2)` to add an element. The expression `[1] + 2` is an error. To combine values of different types, give both lists a common element type, for example `let mixed: [i32 | str] = [1] + ["two"];`.

## Rules

- Add two lists of the same element type to make one list. Preserve every element of the left list in order followed by every element of the right list. An element can have any allowed list element type, including a generic parameter, another list or a function type.
- Multiply a list on either side by an `i32` or `int` count. Repeat the whole list in order. Nonpositive counts and empty inputs produce an empty list. A boolean, float, string or another list cannot act as a count.
- The ordinary precedence of `+` and `*` applies. Evaluate each operand exactly once, left to right, including for empty results. A trap or return stops subsequent work. Even when the count appears first, an oversized repetition fails only after both operands have run.
- Both operations construct a new list with the same elements, subject to the existing sharing rules. Nested objects, captures and buffers are preserved. Rebinding or updating a value leaves previous snapshots intact. The compound forms `xs += ys;` and `xs *= n;` assign the result to a mutable list binding.
- A known list result can supply an element type to literals. For concatenation, the other operand may also supply missing context, including to `[]` or `[Option::None]`. Existing typed lists keep their types. An integer count supplies no element type, so `[] * 3` needs context. There is no element conversion between existing lists.
- As with text repetition, check the result size before allocation. The maximum repetition result is 4,194,304 elements, corresponding to 16 MiB of four-byte slots in Wasm. Use the same element count on CPython. A zero result never requires narrowing an arbitrary-precision count. Concatenation follows ordinary list length and host memory limits.
- The results use the existing list layouts on both targets. Large copies should take time proportional to the result length and perform no per-item managed allocations.

## Alternatives and costs

A method such as `items.repeat(n)` saves an operator case but loses symmetry with strings and bytes. Generating a nested loop would reuse collection lowering, at the cost of per-element dispatch and checks. Bulk copying the slots gives the same semantics. A temporary list still uses space proportional to its length, so iterate a range directly when a stored list is unnecessary.

## Compatibility

The list operations previously failed static checking. The compiler IR adds `ListConcat` and `ListRepeat`. Existing arithmetic, boolean and text operators keep their meanings. The syntax and data layouts of list literals, patterns and comprehensions stay unchanged.

## Verification

Run the guide on both targets. Check both orders of repetition, typed and empty operands, generic functions, list elements that are closures or byte arrays, assignment snapshots, counts outside machine ranges and both sides of the expansion boundary. Compare with explicit loops, test host retention across collection and check package-order determinism. Reject mismatched element types, invalid counts, untyped empties and immutable assignments.

## Decision and evidence

Use native list operations on CPython and copy slots in bulk on Wasm. The [shared size check](../src/check/list_ops.rs) runs after both operands, while the count is still in its original type. This protects both targets against narrowing a large count before the size is known. The list shape can come from a literal or from a resolved expression. A local function named `list` keeps its actual return type.

The [execution suite](../tests/conformance/list_ops.rs) covers the guide, empty values, captures, early exits, snapshots, maximum counts and traps. The [checker tests](../tests/check.rs) reject invalid arguments. The [host fixture](../tests/fixtures/list_ops.goo) exercises 300,006 slots pointing to three tuples on [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs). The [playlist](../examples/playlist.goo) uses both operations inside a generic function.
