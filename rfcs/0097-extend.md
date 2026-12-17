# RFC 0097 · Extending lists and byte arrays

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Buffers and views](0011-ranges-and-buffers.md), [Scalar limits](0012-scalar-expansion.md), [Row traversal](0030-enumerate-zip.md), [List operators](0048-list-operators.md), [Uniform calls](0083-uniform-calls.md), [Set predicates](0092-set-relations.md), [Binary operators](0094-binary-operators.md), [Append context](0096-append-context.md)

## Problem

Adding each stop in a route to a list by repeatedly appending copies the growing list at every step. With `+` a range or a dictionary must first become a separate list. A byte array built from more than one integer has the same problem. Give the compiler both inputs so it can copy the prefix once and traverse the additional elements in order.

## Guide

```rust
fn main() {
  let stops = ["Pier"].extend({"Park": 2, "Hill": 4});
  let numbers = extend([], range(3, 8, 2));
  let rows = [].extend(stops.zip(numbers));
  println(rows);

  let mut word = b"go".extend([111, 100]);
  let original = word.memoryview();
  word = word.extend(b"..!".memoryview()[2..]);
  println(original.decode(), word.decode());

  let bytes = [].extend(original);
  println(bytes, extend(b"", range(65, 68)).decode());
}
```

```text
[("Pier", 3), ("Park", 5), ("Hill", 7)]
good good!
[103, 111, 111, 100] ABC
```

`append` adds one item. `extend` adds every item of its argument. The operation returns a fresh collection. Assign the result to keep the change, as in `word = word.extend(more);`. The saved view still reads `good`. The last line collects the same four bytes as a list of integers.

A range yields `i32` values. For `let ids: [int] = [];`, `ids.extend(range(3))` is a type error. Use `ids.extend(range(3).map(n => int(n)))`. To add UTF-8 bytes, write `buffer.extend(text.encode())`.

## Rules

- `extend(prefix, more)` and `prefix.extend(more)` use ordinary uniform lookup. A receiver method wins. Only a visible binding, declaration or import can replace the prelude operation. A dot can also invoke a callable field. Check the selected signature before using any prelude assumptions.
- A list `[T]` accepts an iterable with element type `T`. Strings yield individual Unicode scalars as `str`. Buffers and views yield `i32` bytes. Dictionary iteration yields keys in insertion order, sets yield their usual sorted order, and rows such as `zip` follow traversal order. Preserve nested items, callbacks and union tags.
- A `bytearray` accepts a buffer, a view or an iterable of `i32` or `int` elements. Every integer must be in `0..=255`. An untyped empty list of byte values uses `i32`. A byte literal in receiver position has type `bytearray`. Stored `bytes` or `memoryview` values need an explicit conversion to be the receiver.
- Give list literals their expected element type. Use a unique list result type if available. Otherwise use the receiver's known elements first and the iterable to fill gaps. `[].extend(range(3))` and `[1].extend([])` both return `[i32]`. For two empty inputs write `let xs: [str] = [].extend([]);` or `list::<str>().extend([])`. Stored collections retain their exact types.
- Evaluate the receiver and then the iterable, once each. Preserve the original receiver if the second argument reassigns a variable. An early return or failure skips subsequent work. Eager calls such as `map` finish before the extension. A direct window on a range or projected rows can supply only the selected elements.
- Return a fresh outer collection, including for an empty suffix. No input is mutated. Retain original data reachable through aliases, closures and views. Appending repeated or overlapping inputs reads the original snapshot.
- Like repetition, extension can expand a compact range into a large collection. After evaluating the two inputs, check the final length before allocating the result. The limit is 4,194,304 list elements or 16,777,216 bytes. A size violation, invalid octet or insufficient host memory fails execution. Ordinary `+` and single-item `append` retain their existing limits.

## Alternatives and costs

A loop using `append` requires repeated copies. Converting the iterable to a temporary with `list` or `bytearray` works but costs extra storage. An in-place method like Python's would make earlier captures and active views observe a mutation. It would also change what readers must know about aliasing. Consistency with Goolang’s `append` lets the compiler safely fill storage that has never been visible to the program.

The same size cap for all extensions makes changing the iterable source predictable. It is more restrictive than ordinary concatenation for two already materialized inputs. For very large existing lists or buffers, use `+` when appropriate or process the input in smaller windows.

## Compatibility

This adds a prelude name. Existing lexical declarations called `extend` keep precedence. No change to `+=` or slice assignment is proposed. Preserve the Wasm and CPython host layouts. Both backends can reuse the result allocation logic for single `append` calls. Rust clients matching every IR operation or instruction will need to handle the new cases.

## Verification

Run the guide and both call forms on every host. Compare results to a separately computed model with empty and repeated inputs, signed values, sliced views, dictionaries, sets, Unicode text, windowed ranges, zipped columns and saved callbacks. Exercise the exact length boundaries and one over, invalid bytes, interruption, aliasing and garbage collection. Inspect generated operations for temporary lists and prefix copies. Compare application and test artifacts after moving declarations, adding unused siblings and qualifying methods. Keep lexical shadowing, user callbacks and field calls working.

## Decision and evidence

The [checker](../src/check/calls/extend.rs) uses the result type or known receiver fields before asking the second argument to supply missing information. For example, in `zip([], [1n]).extend([(load(1), 2)])` an overload of `load` can supply the first column and the second column stays `int`. Both inputs run once in source order.

An early version collected a reversed range on the left before checking the combined size. Both operands now retain direct traversal plans up to the size check. Stored prefixes use one bulk copy, also used by `append`. Rust clients matching the [IR](../src/ir.rs) exhaustively should handle `Op::ListWithPrefix`, `Op::ArrayWithPrefix` and `Inst::PushByte`. The exported layouts are unchanged.

The [graymap example](../examples/graymap.goo) assembles a binary image from a header and two pixel rows. [Execution tests](../tests/conformance/extend.rs) cover evaluation, row inference, length limits and invalid bytes. [Checker tests](../tests/check.rs) inspect the operations. [Module tests](../tests/cli/modules.rs) and [order tests](../tests/order.rs) check lexical lookup and output stability. [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) exercise [shared exports](../tests/fixtures/extend.goo), including host aliases, garbage collection and view lifetimes.
