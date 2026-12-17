# RFC 0100 · Joining text and binary iterables

**Status** Proposed
**Opened** 2026-12-17
**Related work** [Byte literals](0014-contextual-byte-literals.md), [Text methods](0021-text-methods.md), [Sequence windows](0039-sequence-windows.md), [Uniform calls](0083-uniform-calls.md), [Dictionary projections](0091-dictionary-projections.md), [Binary operators](0094-binary-operators.md), [Sequence extension](0097-extend.md)

## Problem

Given a dictionary of stops, it takes `" → ".join(stops.keys())` to print the names. A string needs a list conversion to put a separator between its characters. Binary data often comes in pieces of different types. Today the caller has to convert each piece into the same kind of buffer before joining them.

## Guide

```rust
fn main() {
  let stops = {"port": 4, "hill": 7, "lake": 9};
  println(" → ".join(stops));
  println(join(" / ", stops.keys().reversed().take(2)));
  println("·".join("A🌍文"));

  let code: bytearray = b"ok";
  let name = b"(goo)".memoryview()[1..4];
  let parts: [bytes | bytearray | memoryview] = [b"v1", code, name];
  let mut frame: bytearray = b":".join(parts);
  frame[0] = 86;
  println(frame.decode());
}
```

```text
port → hill → lake
lake / hill
A·🌍·文
V1:ok:goo
```

Iteration over a dictionary visits its keys in insertion order. Use `stops.values()` for the distances. The call `",".join(stops.values())` fails because the elements are integers. To format them explicitly, write `",".join(stops.values().map(n => str(n)))`.

The last join reads the three bytes inside the parentheses. Annotating `frame` gives the separator literal its `bytearray` type, so the joined result is a new byte array. Assigning to `frame[0]` leaves the original chunks unchanged.

## Rules

- Extend `separator.join(parts)` and `join(separator, parts)` under the usual receiver and lexical rules. Select an inherent method first, then a visible function, callback or applicable field before the built-in. A declaration in another file needs an explicit import to participate as a free function.
- Accept the iterable inputs of a `for` loop. Read the visible items in the same order, including dictionary keys, ordered sets, projections, reversals and windows. A `str` supplies one string per Unicode scalar. For an empty input return an empty result. For a single part use its contents alone. Put the separator between every pair of adjacent parts, including empty ones.
- A `str` separator requires `str` items and returns `str`. A binary separator accepts `bytes`, `bytearray` or `memoryview` items and unions containing only these types. Copy just the visible range of each view. A `bytearray` separator produces `bytearray`. A `bytes` or `memoryview` separator produces `bytes`.
- A byte literal used as the separator can take `bytearray` context from the expected result of the built-in. Keep `bytes` as the default. Stored values keep their types. The two call spellings supply the same context.
- Empty lists and sets can obtain `str` or `bytes` from the separator. Keep concrete key and element types. In a direct binary list literal, independently typed binary chunks can share a binary union. An explicit list annotation supplies the union when inference lacks evidence. Keep the ordinary inference rules for list literals outside a join.
- Check every possible element type, even if a window will be empty. Iterating a binary buffer supplies integer octets. To join binary chunks pass a collection of buffers. To assemble integer octets use `bytes` or `bytearray`.
- Evaluate the separator, then the input expression, each once. Preserve callback effects, early exits and snapshots. Replaying positions over an evaluated source must never repeat user code. The result includes no references to mutable input storage.
- Enforce the existing 16 MiB result limit in UTF-8 bytes for text and octets for binary data. Include every separator in the bound, check without wrapping and fail before exposing a partial result. Apply the same rules to Wasm and CPython.

## Alternatives and costs

Explicit conversions are straightforward for small data. They can allocate an entire collection of one-character strings or a separate buffer for each view. A measured join can read saved rows twice while keeping temporary storage bounded. Existing list joins can continue using native operations. Inference for binary parts adds work to the checker, so keep it local to a known built-in call.

## Compatibility

Existing homogeneous lists, result types and the output limit keep their meaning. Programs relying on a computed `bytes` separator still receive `bytes`. No new surface syntax, tuple iteration, implicit string formatting or package visibility is introduced.

## Verification

Run the guide and the rejected integer case. Exercise text scalars, empty parts, mutable arrays, nested views, binary unions, ordered keys and values, windows, callbacks, overloaded names, lexical shadowing and receiver priority. Compare direct and explicit conversions, caller-visible effects and artifacts. Check exact and excessive output bounds on both targets, including long compact inputs. Exercise GC and host buffer layouts.

## Open questions

Should a future design accept a fixed tuple of parts? This proposal follows iteration, so tuples remain fixed records.

## Decision and evidence

Proposed after checking list-only calls, missing literal context and the type mismatch for a list of binary unions. The initial review focuses on keeping program effects in written order and limiting temporary storage.
