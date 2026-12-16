# RFC 0062 · Hexadecimal floating-point text

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Scalars](0009-python-primitives.md), [hexadecimal bytes](0059-hexadecimal.md), [exact ratios](0061-integer-ratios.md)

## Problem

An integer ratio describes a stored float exactly but cannot distinguish the signs of zero. A test fixture or data file can preserve the exact finite binary64 value as short hexadecimal text. Programs need an explicit parser so decimal input retains its current meaning.

## Guide

```rust
const TENTH: float = float::fromhex("0x1.999999999999ap-4");

fn main() {
  println(TENTH == 0.1, TENTH.hex());
  let n = "  -0X1.CP+1  " |> float::fromhex;
  println(n, hex(n));
  println((-0.0).hex(), float::fromhex("1p-1074").hex());
}
```

```text
true 0x1.999999999999ap-4
-3.5 -0x1.c000000000000p+1
-0x0.0p+0 0x0.0000000000001p-1022
```

`float::fromhex("10")` gives `16.0`. `float("10")` gives `10.0`. A binary exponent uses `p` because `e` is a hexadecimal digit. `float::fromhex("1p")` fails because the exponent is incomplete. `0.5.hex(" ")` is a type error. Group separators apply to byte sequences.

## Rules

- `x.hex()` on a `float` returns a lowercase `str`. Spell finite nonzero values with a sign for negative values, `0x`, one leading digit, a point, 13 hexadecimal fraction digits, `p` and a signed decimal exponent. Normal values have leading digit one. Subnormal values use zero and exponent `-1022`. Spell zeros `0x0.0p+0` and `-0x0.0p+0`. Spell infinities `inf` and `-inf` and all NaNs `nan`. NaN payloads and signs do not round-trip.
- `float::fromhex(s)` takes a `str`. Ignore ASCII spaces and characters 9 through 13 around the input. Accept an optional sign, optional `0x`, hexadecimal digits with at most one point, then an optional `p` exponent with an optional sign and decimal digits. The significand needs at least one digit. A written exponent needs at least one digit. Accept either case and the separate signed forms `inf`, `infinity` and `nan`. Reject separators, embedded whitespace, non-ASCII characters and trailing material.
- Interpret the exponent as a power of two. Round once to the nearest binary64 value, breaking ties toward the even significand. Preserve signs on underflow to zero. Reject finite inputs rounding beyond the maximum finite magnitude. Very large exponents remain valid on an all-zero significand.
- Inherit the existing direct, method and pipe rules for `hex` and qualified built-in rules for `fromhex`. Resolve aliases through the result type. Evaluate the input exactly once. The pure scalar forms work in constants and report invalid live data at compile time. Invalid data in an ordinary call fails at runtime.
- Preserve existing byte output, byte decoding, package declarations, decimal conversions and literal grammar.

## Alternatives and costs

Adopt the [Python hexadecimal float forms](https://docs.python.org/3.14/library/stdtypes.html#float.fromhex). Parsing through a decimal approximation adds a second rounding step. Instead, retain the leading significant bits and record whether any dropped digit is nonzero. This gives exact rounding even after a long sequence of trailing zeroes. New literal syntax would require disambiguation from hexadecimal integer method calls.

## Compatibility

The additional receiver and result type select new built-in behavior. Every previously accepted `hex` and `fromhex` call keeps its meaning. No change to the host ABI is needed.

## Verification

Run the guide and check canonical text for every finite binary64 exponent, zeros and nonfinite values. Compare parsing with all supported Python hosts using exact ties, long inputs, large exponent cancellation, overflow and malformed cases. Check aliases, inferred types, constant folding, skipped expressions, call priority and declaration order. Verify both compiler profiles and compare artifacts.

## Decision and evidence

Keep the conversion explicit. Share a [parser and formatter](../runtime/src/hex/float.rs) between constants and Wasm, and use native methods in CPython. The [conformance cases](../tests/conformance/hex_floats.rs) cover the guide, calls, aliases, side effects, constants, overflow and syntax errors. The [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) host tests check both signs and every finite exponent. The [sampling example](../examples/sampling.goo) reloads a saved timestamp before checking its frame number.
