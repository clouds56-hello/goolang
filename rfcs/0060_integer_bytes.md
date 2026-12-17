# RFC 0060 · Integer bits and byte order

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Scalars](0009_python_primitives.md), [buffers](0011_ranges_and_buffers.md), [size limits](0012_scalar_expansion.md), [associated functions](0056_associated_functions.md), [hexadecimal bytes](0059_hexadecimal.md)

## Problem

Reading a signed two-byte measurement requires shifts, indexing, sign handling and bounds checks. The same work repeats in reverse when writing it. A format with variable-width integers also needs a reliable way to choose a width without converting the number to text.

## Guide

```rust
const TAG: int = int::from_bytes(b"GO");
const SIGNED: bool = true;

fn main() {
  let sample = (-300).to_bytes(2, "little", SIGNED);
  println(TAG, TAG.to_bytes(2).decode());
  println(sample.hex(" "), int::from_bytes(sample, "little", SIGNED));
  let mask = (1n << 80) + 3;
  let width = (mask.bit_length() + 7) / 8;
  let packet = mask.to_bytes(width);
  println(mask.bit_length(), mask.bit_count(), packet.len());
  println(int::from_bytes(packet) == mask);
}
```

```text
18255 GO
d4 fe -300
81 3 11
true
```

`256.to_bytes()` fails because the default width is one unsigned byte. Choose `256.to_bytes(2)` to get `b"\x01\x00"`. `int::from_bytes("42")` is a type error. Use `int("42")` for decimal digits or `int::from_bytes(b"42")` to read the two byte values as one number.

## Rules

- `bit_length()` and `bit_count()` on `i32` or `int` return `i32`. Work on the absolute value including for the minimum `i32`. Length counts the bits needed to express the magnitude in binary. Count gives the number of ones in those bits. Both return zero for zero.
- `n.to_bytes(length, byteorder, signed)` returns `bytes`. Its three trailing arguments are optional and positional. Defaults are `1`, `"big"` and `false`. Accept `i32` or `int` for `n` and a nonnegative `i32` length. The result has exactly that many bytes. Reject out-of-range values without truncation. At length zero only zero fits.
- `int::from_bytes(data, byteorder, signed)` returns `int`. It requires a source and has the same order and sign defaults. Accept `bytes`, `bytearray`, `memoryview` and the integer lists, ranges and sets accepted by `bytes(data)`. Use the selected bytes of a view, the iteration order of a collection and strict octet bounds. An empty source gives zero. An empty list has element type `i32` here.
- A byte order is a `str` equal to `"big"` for most significant byte first or `"little"` for least significant byte first. The `bool` sign flag selects two's complement when true and unsigned binary otherwise. For a nonzero width of `b` bits, unsigned values range from zero through `2**b - 1`. Signed values range from `-(2**(b-1))` through `2**(b-1) - 1`. Pad a negative value with ones and any other value with zeroes.
- Integer methods also work as free calls. The constructor works through transparent aliases of `int` and takes its source as the first argument. The existing rules for name resolution, built-in calls, callbacks and evaluation order apply. Evaluate operands once each in source order.
- Support scalar constants with the same signatures and a `bytes` source for `from_bytes`. Type-check all operands of a constant and only evaluate operations reached at runtime. Invalid values in a live initializer are compile-time errors. They fail at runtime in ordinary functions.
- Apply the 16 MiB scalar limit to the requested byte count before allocating output. A decoded `int` has the same maximum magnitude as arithmetic results. A sign byte in the Wasm host representation does not contribute to magnitude.

## Alternatives and costs

An implicit host byte order would make a file depend on the machine that wrote it. Choose explicit order strings and a portable default, following [Python's integer methods](https://docs.python.org/3.14/library/stdtypes.html#int.to_bytes). Keep Goolang built-in arguments positional. A named constant such as `SIGNED` can explain a flag at its call site. A single decoding operation can represent values wider than `i32` without choosing truncation or sign extension for a machine word. Use `i32(value)` for a checked narrowing conversion.

## Compatibility

[RFC 0098](0098_checked_octets.md) extends `int::from_bytes` to dictionary keys and shares traversal with byte constructors. Order and sign arguments still run before the selected octets are checked.

The [hexadecimal decoder](0059_hexadecimal.md) reads character pairs. This decoder reads the input octets directly. Existing integer constructors keep their decimal conversions. User functions, variants, fields and declared methods retain their lookup priority. An older CPython can produce an empty result when asked to write signed `-1` in zero bytes. Reject that lossy case on every target.

## Verification

Execute the guide. Compare every two-byte pattern across both orders and signs. Test default arguments, negative powers of two, very large magnitudes, empty inputs and widths, aliases, sliced views, sorted sets, ordered effects, errors and short-circuiting. Check host representations and the exact size limit. Shuffle package declarations and compare application and test artifacts.

## Decision and evidence

Keep the requested width exact and require a lossless conversion at width zero. The [shared converter tests](../runtime/src/scalar/integer_bytes.rs) compare every two-byte pattern against fixed-width signed and unsigned arithmetic. [Conformance tests](../tests/conformance/integer_bytes.rs) exercise the guide, bit queries, aliases, argument effects and exact bit limits. [Checker tests](../tests/check.rs) cover invalid types, control flow and constant data. [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) check native values, sign extensions, oversize requests and views. The [sensor example](../examples/sensor.goo) reads and writes a mixed record.
