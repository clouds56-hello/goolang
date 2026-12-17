# RFC 0116 · Inserting a list item or byte

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Dictionaries](0010-keyed-collections.md), [Uniform calls](0083-uniform-calls.md), [Slice assignment](0084-slice-assignment.md), [Value search](0085-value-search.md), [Append](0096-append-context.md), [Extend](0097-extend.md), [Octets](0098-checked-octets.md), [Prelude callbacks](0111-prelude-callbacks.md)

## Problem

A print queue accepts a job before the first job of lower priority. A label needs a dash before its last character. Both edits add one item at a position. A slice assignment can do this, but it needs a mutable local, two equal bounds and a replacement sequence. It also needs a separate calculation when the caller counts from the end.

## Guide

```rust
fn main() {
  let before = ["red", "blue"];
  let colors = before.insert(1, "green");
  println(before, colors);
  println(insert([10, 30], -1, 20), [].insert(90, 5));

  let mut label = b"AB".insert(1, ord(b"-"));
  let saved = label.memoryview();
  label[0] = ord(b"X");
  println(saved.decode(), label.decode());
}
```

```text
["red", "blue"] ["red", "green", "blue"]
[10, 20, 30] [5]
A-B X-B
```

Use `insert(xs, i, x)` or `xs.insert(i, x)` to place `x` before item `i` in a new sequence. Position `0` puts it first. Position `-1` puts it just before the last item. Positions beyond either end go to that end. For the final position you can also write `xs.append(x)`.

An existing `bytes` value keeps its type. After `let raw = b"AB";` the expression `raw.insert(1, 45)` fails. Use `bytearray(raw).insert(1, 45)` for an editable result. A literal used directly in the call takes the `bytearray` context, as in the example.

## Rules

- Extend the existing `insert` prelude. Dictionary insertion keeps its key and value types, replacement behavior and entry order. A method on the receiver still has priority in either spelling. Only an explicit dot can select a callable field. Local variables, declarations and imports keep their usual scope. A typed function value such as `let f: ([i32], i32, i32) => [i32] = insert;` uses the selected free function.
- On `[T]` take an `i32` position and an item of type `T`, and return `[T]`. Use the same evidence as `append` for the list and item. The position contributes no element type. For example, `[].insert(0, 4n)` creates an `[int]`. A direct traversal whose stored result is a list can be used in the same way. To insert into a range or a tuple with matching fields, first use `list(values)`.
- On `bytearray` take an `i32` position and an `i32` or `int` value from 0 through 255. A reached conversion outside that interval fails. Return a new `bytearray`. Existing arrays, views, captured values and aliases keep their contents. List elements can still be shared.
- For length `n` and position `i`, use `max(0, n + i)` when `i < 0` and `min(i, n)` otherwise. Compute the sum only for a negative position. Both extreme `i32` positions work without overflow. An empty source has one insertion position. Indexing and slice assignment keep their existing strict bounds.
- Evaluate the source, position and item once in order. A return, loop exit or failure skips later effects. An exit from the position or item still leaves the receiver's list or array type available to check another branch, whether the receiver is stored or read as a traversal. A list result can have at most 4,194,304 elements and a byte array at most 16,777,216 octets, as for `extend`. Check the size after evaluating the arguments and before allocating the result.
- Both targets can replace the empty interval at the chosen boundary with a single element using the slice operation. A direct traversal can check its length first and place the extra item while reading the rows once. Keep the same public host types and garbage collection rules.

## Alternatives and costs

Python inserts into the receiver and returns `None`. Goolang's `append` and dictionary `insert` already give a new value, so this proposal follows them. The copy costs time and space proportional to the result. To add several items together, use one slice assignment or `extend`. Requiring a strictly valid position would agree with indexing. Clipping agrees with Python insertion and the existing search bounds, and makes it simple to insert at either end of an empty list.

## Compatibility

List and byte-array calls that used to fail may now succeed. The spelling of an existing dictionary update or a call to a user function stays the same. No new syntax or public target operation is required.

## Verification

Run the guide and a print queue example. Compare signed positions with native sequence insertion. Check inferred lists and byte buffers, typed callbacks, effect order, shared snapshots, large traversals, failures and exact size boundaries. Verify dictionary and lexical compatibility across module orderings, including names that are visible only through imports. Compare binaries on both targets and force collections with saved results and views.

## Open questions

Removing an item or returning a removed element together with the shorter sequence would need separate rules for missing values.

## Decision and evidence

Adopt clipped positions and return an independent sequence so [the print queue](../examples/priority_queue.goo) can retain its earlier state. The [checker](../src/check/calls/updates.rs) uses the established splice for a stored sequence. Building a temporary list before insertion made a large reversed range allocate before its size could be checked. The revised implementation checks a direct traversal first and writes its rows into the result as it goes.

The [execution tests](../tests/conformance/sequence_insert.rs) exercise signed extremes, direct rows, exits and both size limits. The [host fixture](../tests/fixtures/insert.goo) retains a list, array and view across collections. The prototype matched native insertion in 32,000 generated cases per host. The [package tests](../tests/cli/modules.rs) and [order tests](../tests/order.rs) cover lexical lookup, dictionary compatibility and artifact equality. A comparison of 16,800 `append` and `with_byte` programs caught a change to error locations. Preserving their original receiver check restored all the earlier diagnostics and artifacts.
