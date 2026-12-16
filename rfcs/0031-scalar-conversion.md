# RFC 0031 · Character codes and Unicode scalars

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Python scalar values](0009-python-primitives.md), [ranges and buffers](0011-ranges-and-buffers.md), [text methods](0021-text-methods.md)

## Problem

Reading a single character and writing its numeric value should be straightforward. The character `"é"` has one scalar value and two UTF-8 bytes. A protocol field such as `b"\xe9"` has one octet and may contain any value from 0 through 255. A programmer needs a way to express which unit to read.

## Guide

```rust
const FIRST: i32 = ord("A");
const LAST: str = chr(FIRST + 25);

fn main() {
  println(FIRST, LAST, "é".ord(), "é".encode().hex());
  let mut field: bytearray = b"\xe9";
  let saved = memoryview(field);
  field[0] = FIRST;
  println(ord(field), saved.ord(), saved |> ord |> chr);
  let codes = [ord(c) for c in "A🌙"];
  println(codes, "".join([chr(n) for n in codes]));
}
```

This prints

```text
65 Z 233 c3a9
65 233 é
[65, 127769] A🌙
```

`ord(b"\xc3\xa9")` fails because the input has two octets. Use `ord(b"\xc3\xa9".decode())` to read the UTF-8 character, or index the buffer to read an individual byte.

## Rules

- `ord` takes one `str` containing exactly one Unicode scalar or one `bytes`, `bytearray` or `memoryview` containing exactly one octet. It returns that scalar or byte value as an `i32`. Combining sequences count each scalar separately. There is no normalization or implicit decoding.
- `chr` takes one `i32` or `int` and returns a one-scalar `str`. Accept 0 through `0x10ffff` inclusive, excluding the surrogate range `0xd800` through `0xdfff`. Check the full input before converting to a smaller integer. Booleans require explicit conversion.
- Ordinary calls, receiver syntax and pipes follow existing lookup and left-to-right evaluation. User declarations take priority, followed by callable record fields on a receiver. Scalar calls and methods work in constants. Invalid input values fail during constant evaluation or at runtime. Type and arity errors are diagnosed during checking.
- Use the same scalar validation at the Python boundary, including for a host string containing a single surrogate. Wasm strings continue to contain valid UTF-8. Byte arrays and views retain their original contents.

## Alternatives and costs

A separate character type would require conversions for indexing, iteration and joining. A one-scalar string already works with those operations. Allowing surrogate values would make some strings impossible to encode as UTF-8. The Python target needs a range check to enforce this invariant.

## Compatibility

The only new names are built-in functions. There are no new keywords, types or host layouts. Existing packages that define either name retain their meaning regardless of declaration order.

## Verification

Run the guide and round trips at encoding boundaries. Cover all octets, zero, combining marks, astral characters, noncharacters, the surrogate gap, overlarge integers and wrong lengths. Test both constant errors and dynamic failures, host calls, shadowed names and declaration permutations on Wasm and every supported CPython version.

## Decision and evidence

Reuse `i32` and single-scalar strings so the result works directly with iteration and indexing. The [execution tests](../tests/conformance/characters.rs) run the guide and check every octet, boundaries, snapshots, inference and call resolution. [Checker tests](../tests/check.rs) verify invalid constants and operands. The [Python](../tests/python.rs) and [Wasm](../tests/wasm.rs) host tests exercise exported conversions, invalid surrogates and GC retention. [Declaration permutations](../tests/order.rs) include forward references in folded and dynamic conversions.
