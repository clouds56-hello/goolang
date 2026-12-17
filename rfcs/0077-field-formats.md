# RFC 0077 · Text and integer formats in interpolated strings

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Interpolation](0022-interpolation.md), [Padding](0068-padding.md), [Integer bases](0063-integer-bases.md), [Scalar limits](0012-scalar-expansion.md)

## Problem

A receipt might show a right-aligned quantity, a shortened product name and a hexadecimal product code. Building each field from separate conversions and padding calls scatters the presentation rules through the expressions. Placing the format beside the value gives the checker a chance to point to the exact mistake.

## Guide

```rust
fn main() {
  let label = "茶 leaves";
  let id = 42;
  let stock = 1234567n;
  println(f"|{label:.<10.5s}| {id:#06x} {stock:,d}");
  println(f"{-7:04d} {id:+d} {0x1f319:c}");
  println(f"{label!r:>12}");
}
```

```text
|茶 lea.....| 0x002a 1,234,567
-007 +42 🌙
  "茶 leaves"
```

The first field keeps five Unicode scalars, then fills the remaining positions with dots. The zeroes in `#06x` go between the prefix and the hexadecimal digits. Use `!s` to select the regular display as text and `!r` to include a string's quotes and escapes.

A field such as `f"{42:.2d}"` is a compile-time error. Integer digits cannot be shortened by a precision. Use `f"{42:02d}"` for a minimum of two places.

## Rules

A field has an ordinary expression, an optional conversion (`!s` or `!r`), and an optional colon followed by a literal specification. [RFC 0108](0108-ascii-display.md) adds `!a`. [RFC 0109](0109-interpolation-labels.md) allows `=` after the expression and before any conversion. Empty specifications leave display unchanged. Braces in the enclosing string keep their existing escape rules. A specification contains no nested expressions. A colon in a label, a typed pattern, a qualified name, an argument list, a dictionary or a record keeps its existing meaning.

Read the specification from left to right. Square brackets below mark optional parts.

```text
[[fill]align][sign][#][0][width][group][.precision][type]
```

- Width and precision are nonnegative ASCII decimal numbers up to 16,777,216. A dot requires at least one digit. Width counts Unicode scalars, including the sign, prefix and separators. It is a minimum. A longer result stays intact. Precision on text keeps at most that many scalars before alignment.
- Alignment is `<` for left, `>` for right or `^` for centered. An odd extra space goes on the right when centering. Integer `=` alignment places padding after the sign and base prefix. The fill is one Unicode scalar followed by an alignment. It defaults to a space. String escapes work in the specification. Use an escape for a brace or a colon as fill.
- For `str` the default presentation is `s`, left-aligned. Both conversions produce text before formatting, so `f"{[1, 2]!s:>9}"` formats the ordinary list display. Text rejects signs, `#`, grouping and `=` alignment.
- For `i32` and `int` the default presentation is `d`, right-aligned. The numeric types are `b` for binary, `o` for octal, `d` for decimal, `x` for lowercase hexadecimal and `X` for uppercase hexadecimal. A minus sign precedes the magnitude of a negative input. A sign option of `+` or a space marks nonnegative numbers too. The default `-` shows only minus signs. The `#` flag adds `0b`, `0o`, `0x` or `0X` where applicable. Decimal accepts `#` without adding a prefix.
- A zero before the width supplies a zero fill when there is no explicit fill. On an integer with no explicit alignment it selects `=`. On text the default alignment stays left. An explicit fill and alignment take precedence.
- A comma groups decimal digits from the right in threes. An underscore does the same for decimal and groups the other bases in fours. Zeroes inserted by sign-aware zero padding take part in grouping. Inserting a separator can make the result one character wider than requested.
- The integer presentation `c` uses the Unicode scalar at the given code point. Invalid code points, including surrogates, fail like `chr`. Signs, `#`, precision and grouping are invalid for `c`.
- Other displayable values can use a conversion followed by a text format. Intrinsic display and conversions are independent of local and package names. Unconverted nonempty formats in this RFC require text or an integer. [RFC 0078](0078-real-formats.md) adds real number presentations.
- Each field evaluates once in order. Short-circuiting, early exits and package-wide constant evaluation follow the original interpolation rules. Validate even skipped specifications. Only evaluated fields perform data-dependent conversions. Apply the 16 MiB UTF-8 limit to the rendered field and the joined result. Preserve the [host conversion limits](../docs/targets.md#resource-behavior).

## Alternatives and costs

The [Python format specification](https://docs.python.org/3/library/string.html#format-specification-mini-language) supports sign-aware padding and grouping. [Rust formatting](https://doc.rust-lang.org/std/fmt/#fillalignment) also places fill and alignment directly before the width. Literal specifications let the compiler reject type mistakes, precompute field options and bound allocation. A dynamic format operation would need another evaluation and error model. Locale-sensitive output would make reproducible output depend on the host.

## Compatibility

A field with no new syntax preserves its existing display. Rust callers inspecting `FormatPart` can match its `conversion` and `spec` fields. The previous `quoted` flag represented only `!r`. The two backends keep their host interfaces. The Wasm evaluator receives checked formatting options. The CPython emitter can call the native formatting method after performing any required Goolang display conversion.

## Verification

Run the guide and a complete application. Check each alignment, multibyte fill characters, escaped braces, named arguments, type annotations, nested fields, constants, negative integers, large magnitudes, padding, grouped bases, scalar boundaries and incorrect flags. Compare independent results for both targets. Verify order-independent packages, skipped operations, captured values, size failures and byte-for-byte reproduction.

## Decision and evidence

Adopt checked literal specifications and the explicit `!s` conversion. The [options](../runtime/src/scalar/format/spec.rs) determine the representation once. The [Rust formatter](../runtime/src/scalar/format.rs) groups digits after inserting sign-aware zeroes. A direct text precision on Wasm can read a prefix from a host string larger than the result limit.

The [conformance cases](../tests/conformance/field_formats.rs) exercise expression boundaries, earlier constants, early exits and captures. The [host fixture](../tests/fixtures/field_formats.goo) checks code points, UTF-8 block boundaries and storage limits. A differential run compared 224,900 fields from 6,400 specifications on each of five hosts. The [byte dump](../examples/dump.goo) combines a hexadecimal offset with a left-aligned column of bytes.
