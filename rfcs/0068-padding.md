# RFC 0068 · Field padding for text and binary data

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Python primitives](0009-python-primitives.md), [scalar limits](0012-scalar-expansion.md), [case methods](0055-case-methods.md), [quotient and remainder](0066-divmod.md)

## Problem

Displaying a time such as `01:05` currently requires a helper to add zeroes. Aligning names and writing fixed-width fields in a binary file also require repeated length calculations. Signed numbers need the extra zeroes after the sign.

## Guide

```rust
const CODE: str = "-7".zfill(4);

fn main() {
  println(CODE, "茶".ljust(3, "."), "7".rjust(2, "0"));
  println("a".center(4, "."), "ab".center(5, "."));
  let mut label: bytearray = b"ab";
  let field = label.rjust(4, b".");
  label[0] = 90;
  println(field.hex(), label.hex());
}
```

```text
-007 茶.. 07
.a.. ..ab.
2e2e6162 5a62
```

## Rules

- Add `ljust(width, fill)`, `rjust(width, fill)` and `center(width, fill)` with an optional fill, and `zfill(width)`. Each method accepts ordinary direct and pipe calls under the existing resolution rules. Evaluate receiver, width and fill once in that order.
- A `str` counts Unicode scalar values. A binary sequence counts bytes. Return the receiver's type for `str`, `bytes` and `bytearray`. A `memoryview` gives `bytes` from its visible range. A `bytearray` result has independent storage even if no padding is necessary.
- The width is an `i32`. A width no larger than the current length preserves the contents. This includes negative widths. Never truncate.
- Default to one ASCII space. An explicit text fill must be a `str` of one scalar. For binary data accept one byte from `bytes`, `bytearray` or `memoryview`. Check the type statically, including on unused constant paths. Validate the length whenever the call runs, including for a width smaller than the current length. Reject `"a".center(2, b".")` while checking. Reject `"a".center(1, "..")` at runtime or during evaluation of a live constant.
- `ljust` pads on the right and `rjust` pads on the left. `center` splits the gap evenly. For an odd gap, put the unmatched unit on the left if the width is odd, and on the right if the width is even.
- `zfill` pads on the left with ASCII zeroes. Preserve an initial ASCII `+` or `-` as the first unit and insert zeroes immediately after it. Other prefixes have no special meaning.
- Direct calls and receiver calls on scalar constants yield `str` or `bytes`. Limit each result to 16 MiB, counting UTF-8 bytes for text. Check the exact size before allocating padding even when the requested width fits in `i32`.

## Alternatives and costs

[Python's text methods](https://docs.python.org/3.14/builtins/stdtypes.html#str.center) and [binary methods](https://docs.python.org/3.14/builtins/stdtypes.html#bytes.center) agree on alignment. [Sign-aware padding](https://docs.python.org/3.14/builtins/stdtypes.html#str.zfill) is useful for identifiers as well as numbers. Counting terminal cells would require grapheme segmentation and a display policy. Scalar counts agree with `len` and slicing. Text containing wide characters or combining marks can still span a different number of display columns.

## Compatibility

No new syntax. User functions, fields, methods and local callables keep their existing precedence. Wasm can use the same padding routine as package constant evaluation. The Python target can check expansion and call the native methods. Views and mutable data follow the existing snapshot rules.

## Decision and evidence

Use one [padding routine](../runtime/src/scalar/padding.rs) for constants and Wasm. Python performs [a size check](../src/python/emit/limits.rs) before the native operation. Both [host](../tests/fixtures/padding.goo) and [language tests](../tests/conformance/padding.rs) cover the four receiver types. See [minutes](../examples/minutes.goo) and [receipt](../examples/receipt.goo) for clock fields and signed amounts.

## Verification

Run the guide on both targets. Compare all alignments with Python over positive and negative widths, asymmetric gaps, multibyte scalars, signs, empty inputs and arbitrary bytes. Exercise invalid fills, snapshots of nonzero view offsets, order of evaluation, shadowing, package constants, collection and limits at both ends of the `i32` range. Verify examples and compare clean builds.
