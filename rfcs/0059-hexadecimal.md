# RFC 0059 · Hexadecimal byte conversions

**Status** Implemented, callbacks extended by [0112](0112-qualified-callbacks.md)
**Opened** 2026-12-17
**Related work** [Byte buffers](0011-ranges-and-buffers.md), [scalar limits](0012-scalar-expansion.md), [contextual byte literals](0014-contextual-byte-literals.md), [associated functions](0056-associated-functions.md)

## Problem

A packet dump often groups bytes into words. Goolang can print contiguous lowercase hexadecimal digits, but reading the dump back takes a manual loop. A caller also needs to specify whether to keep the result immutable or edit it.

## Guide

```rust
const HEADER: bytes = bytes::fromhex("00 01 02 03 04");

fn main() {
  println(HEADER.hex("-", 2));
  println(HEADER.hex(b"-", -2));
  let mut data = bytearray::fromhex("67 6F 6f");
  let original = memoryview(data);
  data[0] = 71;
  println(original.decode(), data.decode());
  println(bytes::fromhex(original.hex(" ")) == b"goo");
}
```

```text
00-0102-0304
0001-0203-04
goo Goo
true
```

For a round trip use no separator or ASCII whitespace. `bytes::fromhex("6 7")` fails because a space interrupts the first byte. `b"ab".hex(1)` is a type error because the first argument supplies the separator.

## Rules

- `hex(raw)` and `raw.hex()` return two lowercase ASCII digits per byte in order. Accept `bytes`, `bytearray` or the selected region of a `memoryview`. Free functions and method calls accept the same trailing arguments.
- The optional separator must be a `str` or `bytes` value containing exactly one ASCII character, including when the input is empty. The optional second argument after the receiver is an `i32` group size. It requires a separator and defaults to one. Positive sizes count bytes from the right, negative sizes from the left. Zero suppresses separators. Use the full magnitude even for `-2147483648`. Never insert a leading or trailing separator.
- `bytes::fromhex(source)` returns `bytes` and `bytearray::fromhex(source)` produces a fresh `bytearray`. Accept `str`, `bytes`, `bytearray` and `memoryview`. Read ASCII digits `0` through `9` and `A` through `F` in either case. Skip ASCII space and bytes 9 through 13 only before, between or after complete pairs. Empty or whitespace-only input produces an empty result. Reject all other characters, incomplete pairs and prefixes such as `0x`.
- Resolve these built-ins through their result type, including transparent aliases. They take one positional argument. [RFC 0112](0112-qualified-callbacks.md) allows a typed callback such as `fields.map(bytes::fromhex)`. Declared functions, variants and user-defined associated functions keep their usual resolution. No unqualified `fromhex` binding is added.
- Evaluate each operand once in source order. Pure scalar constant expressions support direct `bytes::fromhex` calls and free or method `hex` calls on `bytes`. Check types even in skipped operands of a constant expression. Invalid data in a live constant is a compile-time error. The same data fails at runtime in ordinary code.
- Apply the [16 MiB result limit](0012-scalar-expansion.md) to decoded octets and encoded text including separators. For `n` bytes the text length is `2 * n` plus `(n - 1) / abs(group)` rounded down when `n` and the group are nonzero and a separator was supplied. Check this length before formatting.

## Alternatives and costs

A global `fromhex` would need context or an extra conversion for an editable result. Using the type name follows existing qualified calls. Accepting any punctuation while reading would hide corrupt input. Choose the [Python hexadecimal conventions](https://docs.python.org/3.14/library/stdtypes.html#bytes.fromhex) for the lexical rules and [group sizes](https://docs.python.org/3.14/library/stdtypes.html#bytes.hex). Older CPython versions need a compatibility path for binary input.

## Compatibility

Calls with no separator retain their output. CPython now rejects oversized plain hexadecimal results at the same boundary as WebAssembly. Existing byte literal inference, update semantics and host representations remain unchanged.

## Verification

Run the guide, compare all byte values and grouping directions, and exercise aliases across shuffled declarations. Check malformed digits, each whitespace character, skipped expressions, view offsets, fresh arrays, split pairs at chunk boundaries and the exact result limit. Test the native host interfaces and all supported CPython bytecode versions.

## Decision and evidence

Use the result type to choose the decoder. Keep separator handling strict, including on empty inputs. On a CPython host a sliced view can skip bytes. Normalize the selection for decoding so it works even when the native method requires contiguous input.

The [conformance suite](../tests/conformance/hex.rs) runs the guide, exercises grouped output and crosses input blocks. The [converter tests](../runtime/src/hex.rs) cover all octets and input split points. [Checker tests](../tests/check.rs) cover diagnostics, skipped operands and cycles. The [CPython](../tests/python.rs) and [Wasm](../tests/wasm.rs) suites test exact bounds with host inputs larger than 32 MiB. Try the [palette example](../examples/palette.goo).
