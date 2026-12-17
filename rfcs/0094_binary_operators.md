# RFC 0094 · Byte literals and binary view operands

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Byte arrays and views](0011_ranges_and_buffers.md), [Scalar expansion](0012_scalar_expansion.md), [Contextual byte literals](0014_contextual_byte_literals.md), [Indexed updates](0080_indexed_updates.md), [Uniform calls](0083_uniform_calls.md)

## Problem

Building a line from parts requires explicit conversions even when the result type is clear. `let mut line: bytearray = b"> ";` accepts a byte literal, but splitting the prefix across `b">" + b" "` loses that context. Appending a slice of a larger buffer also requires copying the slice into a second buffer first. A view already gives the start and length needed to copy the slice straight into the result.

## Guide

```rust
fn main() {
  let row = b"[goo!]";
  let body = row.memoryview()[1..4];
  let mut line: bytearray = b">" + b" ";
  let prefix = line.memoryview();
  line += body;
  line[0] = 43;
  println(prefix.tobytes(), line);
  let label = b"id=" + body;
  let mut rule: bytearray = 3 * b"-";
  rule[1] = 43;
  println(label, rule);
}
```

```text
b'> ' bytearray(b'+ goo')
b'id=goo' bytearray(b'-+-')
```

The first view still sees the two original characters. The label has type `bytes`. The rule has type `bytearray` and can be edited through its mutable binding.

A view has no concatenation result kind of its own. To put the view first, choose `body.tobytes() + b"!"` or `bytearray(body) + b"!"`. A stored byte string keeps its type, so `let raw = b"go"; let data: bytearray = raw + b"o";` fails. Write `bytearray(raw) + b"o"` for an array result.

## Rules

- In `left + right`, a `bytes` or `bytearray` left operand accepts `bytes`, `bytearray` or `memoryview` on the right. Keep the left type. Copy exactly the visible octets, including for a nested slice or an empty view. A view on the left remains an error.
- When the expected result can be `bytearray` and cannot be `bytes`, pass that context to a byte literal supplying the left side of `+` or the repeated side of `*`. Follow these positions through nested operators, block results and alternative branches. A uniquely determined generic result can also pass the hint on to a literal, as in `keep(b"g") + body` with `fn keep<T>(x: T) -> T { x }`. The count can come first or last. Use its ordinary integer type.
- In the absence of that context a literal defaults to `bytes`, even in a mutable binding. A union accepting both types and a call with multiple candidate signatures keep the default. Apply the same rules in dot and ordinary calls. Existing values keep their own type. A `memoryview` repeated with an integer still produces `bytes`. Keep the existing repetition limit.
- Evaluate operands once in source order. For `+=`, use the value read from the destination as the left operand. Preserve [indexed update order](0080_indexed_updates.md) for lists and dictionaries. The result is a new value. Earlier captures and views stay valid, including a view of the destination itself. A return or other exit during either operand of `+` or `*` skips the remaining work.
- On Wasm read a view's backing buffer and start offset while the descriptor is live. On CPython add the native operands, including a native view, with ordinary addition. In-place host operations could change snapshots or fail when a view is open.

## Alternatives and costs

Requiring `.tobytes()` works but allocates a temporary proportional to the view length. Using `bytearray` whenever a mutable binding occurs would change unannotated literals and overload dispatch. Inferring the result from the suffix would also change `b"a" + bytearray(b"b")`. Retaining the left type keeps mixed concatenation predictable. Repeated appends still copy the growing prefix and can take quadratic time.

## Compatibility

[RFC 0102](0102_shared_parameter_types.md) allows a shared `bytearray` parameter type to reach literal operands when several candidate signatures agree on it.

Keep all existing syntax, host signatures, GC rules and module visibility. Preserve ordinary arithmetic, list and text operations, and the meaning of explicit constructors. The rules extend literal context to expressions that previously needed a conversion. Rust consumers that match every `ir::Op` variant must handle `ConcatView`. It takes a byte string or byte array first and a view second.

## Verification

Run the guide and compare inferred programs against explicit equivalents across declaration orders and four output formats. Test right-hand views of both host buffer kinds, offsets, zeroes, high octets, repetition counts, aliases, unions, callbacks and lexical receiver resolution. Check snapshots, effects, early exits, invalid operand types and both host interfaces, including Wasm collections while views are live.

## Open questions

Should a future extension allow a view as the left operand and return `bytes`, like repetition? Existing `join` calls already accept lists of views.

## Decision and evidence

Implemented the left-type rule and kept views as suffixes. Both targets can append a view without creating an intermediate byte string. The [checker](../src/check/list_ops.rs) uses the literal's result position to keep byte-array context out of count expressions. The [Wasm helper](../src/wasm/runtime.rs) checks offsets and lengths against the backing buffer. The [CPython emitter](../src/python/emit.rs) uses native addition.

The [running cases](../tests/conformance/binary_operators.rs) cover aliases, overloads, effects, interrupted evaluations, the 16 MiB repetition boundary and larger concatenations. The [checker](../tests/check.rs), [order](../tests/order.rs) and [module](../tests/cli/modules.rs) tests exercise invalid types, explicit equivalents and lexical resolution. A [shared library](../tests/fixtures/binary_operators.goo) drives the [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) tests for nested views, snapshots and collection. Try the [frame example](../examples/frames.goo).
