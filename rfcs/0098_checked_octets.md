# RFC 0098 · Checked integer inputs for bytes

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Ranges and buffers](0011_ranges_and_buffers.md), [Scalar limits](0012_scalar_expansion.md), [Byte literals](0014_contextual_byte_literals.md), [Integer bytes](0060_integer_bytes.md), [Indexed updates](0080_indexed_updates.md), [Uniform calls](0083_uniform_calls.md), [Appending one element](0096_append_context.md), [Extending a sequence](0097_extend.md)

## Problem

A program can append a computed `int` to a byte array with `data.extend([n])`. With `data.append(n)` the checker requires `i32`. The same restriction applies to replacing a single byte. When constructing a buffer from an iterable, a direct range can be checked cheaply but `bytes(range(2147483647).reversed())` tries to build a list of more than two billion integers before noticing that most values cannot be bytes.

## Guide

```rust
fn main() {
  let mut word = b"go".append(111n);
  let old = word.memoryview();
  word[0] = int("71");
  println(old.decode(), word.decode(), word.with_byte(0, 66n).decode());

  let codes = {79n: "first", 75n: "second"};
  println(codes.bytes().decode(), int::from_bytes(codes));
  let ramp = range(2147483647).take(4).reversed().bytearray();
  println(ramp.hex(), int::from_bytes(ramp, "little"));
}
```

```text
goo Goo Boo
OK 20299
03020100 66051
```

A byte is an integer from `0` through `255`. Writing `word[0] = 256n;` fails at runtime. A string such as `"A"` is a type error here. Write `word[0] = ord("A");` for a single ASCII character. For UTF-8 text, use `word.extend(text.encode())`.

## Rules

- The prelude accepts an `i32` or `int` value in `data.append(value)` and `data.with_byte(index, value)` on a `bytearray`. The same rule applies to the ordinary call forms and to `data[index] = value;`. Check each byte without wrapping or truncation, including values outside the range of `i32`. A read still produces `i32`.
- Use the width of the supplied value. When a generic result needs context, keep the existing `i32` default unless the expression supplies an `int` result. Follow the block's actual bindings, including results of overloaded calls. A callback with an explicit integer return can supply the width of a missing result. Keep the usual source order and type checks on all branches.
- Preserve the existing type of an index, `i32`. Compound assignment computes a new element with the existing operator rules and still requires an `i32` result. Other destinations such as a list of `i32` retain their own element type.
- `bytes(data)`, `bytearray(data)` and `int::from_bytes(data, ...)` accept any supported iterable of `i32` or `int`. Use the visible order of the input. This includes dictionary keys in insertion order, values from an explicit `values()` projection, sets in sorted order and the selected rows of a range or reversed window. Check only the selected values. An empty input contributes no bytes. Supply `i32` for an otherwise untyped empty list or set of bytes. Independent type parameters, such as the value type of an empty dictionary, still need evidence.
- Keep existing zero-argument constructors, buffer and view conversions and byte counts. In `bytes(n)` and `bytearray(n)` a single integer is a length. Use `bytes([n])` for a single byte or `n.to_bytes(width)` for its binary representation. `int::from_bytes` still requires a buffer or iterable and keeps its byte order and sign rules.
- Apply constructor and update rules only after resolving the receiver method, lexical bindings and callable fields as in [RFC 0083](0083_uniform_calls.md). Preserve any applicable first-argument context, including byte literals used as arrays. There are no implicit imports or general integer conversions.
- Evaluate the receiver and arguments once in source order. For `int::from_bytes`, evaluate the order and sign arguments after the source and before converting its elements. Eager calls such as `map` still run to completion first. Keep all input values, aliases, captures and views unchanged.
- A valid range has distinct values and at most 256 can be octets. Reject a direct range traversal with more than 256 selected rows before allocating a result. Check the actual values for shorter ranges. A large source with a small window remains usable. Keep the existing limits for zero filling and for integer results.

## Alternatives and costs

Explicit `i32(n)` at every write repeats a check the byte operation can already perform. Extending with a one-item list costs an extra allocation. Changing all indexed writes to perform numeric conversions would weaken element typing elsewhere. The proposed exception is local to the byte boundary. A separate list before byte conversion is straightforward but can use several times the result's storage. Reading direct rows requires preserving the order of checks and using private storage during construction.

## Compatibility

Existing successful source programs keep their results. Some previous type errors now reach the runtime byte check. For example, `data.append(256n)` fails at execution just as `data.append(256)` already does. Neither target changes its host representation. Constant expressions keep the existing set of supported source types. Rust clients that inspect every IR operation may need to handle additional cases for direct conversion.

## Verification

Run the guide and a practical example on Wasm and all supported Python versions. Check both integer widths, all octets, huge values of either sign, short and oversized range windows, empty collections, integer keys, projections, views, sign and byte order. Test errors, early exits, effects, scope and order of declarations. Inspect emitted operations for unwanted list materialization, verify GC and caller snapshots with host inputs, and compare results to an independent model.

## Decision and evidence

The [constructors](../src/check/calls/buffers.rs) use the same checks as [byte extension](../src/check/calls/extend.rs). The [type preview](../src/check/related.rs) can use the original `i32` default for missing generic results. Always passing that type hid computed `int` values inside blocks. Removing it entirely broke expressions such as `first_item([])` in a branch that would have received a result type from the byte write. The final checker follows block bindings and callback returns, and tries the default within its normal work limit.

Rust clients matching every [IR operation](../src/ir.rs) should handle `Op::ArrayFromList` for a direct conversion from a list of `i32` and `Op::FinishBytes` for a newly filled array that becomes a byte string. Wasm reuses that private storage. Both targets copy a host array converted to `bytes`.

Run [the subnet package](../examples/subnet/src/main.goo) to try the syntax. [Execution tests](../tests/conformance/checked_octets.rs) check the guide, visible rows, order, bounds, callbacks and saved values. [Compiler tests](../tests/check.rs) inspect the range check and allocations. [Package](../tests/cli/modules.rs) and [order tests](../tests/order.rs) exercise method priority and lexical scope. [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) use the [same exported functions](../tests/fixtures/checked_octets.goo) with host inputs and saved views.
