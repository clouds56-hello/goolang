# RFC 0063 · Integer bases

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Scalars](0009-python-primitives.md), [expansion limits](0012-scalar-expansion.md), [byte conversions](0060-integer-bytes.md), [hexadecimal floats](0062-hex-floats.md)

## Problem

A permissions field may arrive as octal, a flag mask as hexadecimal and a debugging display as binary. Programs need to convert those values without writing a digit loop or deciding how many bytes to allocate. The width of the result and the base of the input are separate choices.

## Guide

```rust
const MASK: int = int("0x_2a", 0);

fn main() {
  println(bin(MASK), MASK.oct(), MASK |> hex);
  let mode = "755" |> i32(8);
  println(mode, mode.oct());
  println(int("Z", 36), i32(b"-0B101", 0), (-255).hex());
  assert(int(hex(MASK), 0) == MASK);
}
```

```text
0b101010 0o52 0x2a
493 0o755
35 -5 -0xff
```

`int("010", 0)` fails. Use `int("010")` for decimal ten or `int("010", 8)` for octal ten. `hex(255, "-")` is a type error. Grouping belongs to byte sequences.

## Rules

- `bin(n)`, `oct(n)` and `hex(n)` take one `i32` or `int` and return a lowercase `str`. Prefix the magnitude with `0b`, `0o` or `0x`. A negative sign comes before the prefix. Always write at least one digit. For instance, `bin(0)` gives `"0b0"` and `hex(-1)` gives `"-0x1"`. For a fixed-width binary encoding use `to_bytes`.
- `int(s, base)` and `i32(s, base)` take `str`, `bytes`, `bytearray` or `memoryview` as the first argument and `i32` or `int` as the second. Read binary inputs in logical order as ASCII. A string may also use Unicode decimal digits and surrounding Unicode whitespace as in decimal conversions. Letters `a` through `z` in either ASCII case have values 10 through 35.
- A base is zero or 2 through 36. Ignore surrounding whitespace. Read an optional sign and at least one digit. Bases 2, 8 and 16 allow their matching prefix in either case. Other letters retain their ordinary digit values when in range. For example, `int("0b10", 16)` is `2832n`.
- For base zero, use the prefix if present. Otherwise read decimal, with the restriction that an initial zero allows only zeros in the remaining digits. One underscore may separate consecutive digits or immediately follow a prefix. Reject other underscores, missing digits, out-of-range digits, internal whitespace, trailing material and embedded zero bytes.
- An `i32` conversion checks the signed range. Integer input and output retain the existing scalar limits. Count the sign, prefix and digits in the formatted size and check before allocating the result. Respect the interpreter's configured [digit limit](https://docs.python.org/3/library/stdtypes.html#integer-string-conversion-length-limitation) for conversions involving bases other than powers of two.
- Use ordinary direct calls, methods and pipes. Evaluate arguments once from left to right. Keep declared functions, receiver methods and function fields ahead of the built-ins. The pure scalar forms work in constant expressions. Report invalid data in live constant expressions at compile time and in executed code at runtime. Check types even for skipped constant expressions.

## Alternatives and costs

The explicit base follows [Python integer construction](https://docs.python.org/3.14/builtins/functions.html#int). A default of zero for all text would change `int("012")`. Keeping the default decimal also avoids treating arbitrary input as source code. A general formatting language could cover these forms, but direct [binary](https://docs.python.org/3.14/builtins/functions.html#bin), [octal](https://docs.python.org/3.14/builtins/functions.html#oct) and [hexadecimal](https://docs.python.org/3.14/builtins/functions.html#hex) conversions produce unambiguous text that base zero reads back.

## Compatibility

Existing zero- and one-argument constructors retain their meanings. Byte grouping and exact float formatting remain available on their original types. Integer output writes no Goolang literal suffix. There are no new keywords or changes to the host layout.

## Verification

Compare valid and invalid data for every base, including Unicode digits, prefix ambiguity, long runs of zeros, underscore placement, signs and limits. Exercise byte buffers, view offsets, constant evaluation, name resolution, nested expressions, declaration order and both targets. Check the largest allowed formatted results and one extra digit or sign. Test the guide and examples, run both compiler profiles and reproduce artifacts from a clean build.

## Decision and evidence

Use the existing integer constructors for checked input and share the base parser with decimal text. Keep the prefixed output independent of storage width. The [parser tests](../runtime/src/scalar/radix.rs) compare signed values across every base, including long strings whose leading group is short. The [conformance tests](../tests/conformance/integer_bases.rs) check the guide, constants, argument evaluation, input blocks, name resolution, overflow and exact output lengths. [CPython](../tests/python.rs) checks host limits and allocation failures. [Wasm](../tests/wasm.rs) checks signed results and reads long strings of leading zeros without growing memory. The [permissions example](../examples/modes.goo) exercises octal, binary and hexadecimal round trips for all nine-bit modes.
