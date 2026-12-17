# RFC 0078 · Real number formats in interpolated strings

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Field formats](0077-field-formats.md), [Rounding](0074-round.md), [Exact ratios](0061-integer-ratios.md)

## Problem

A stopwatch may need two decimal places, a rate one decimal place and a measurement just three significant digits. Rounding the input and then converting to a string loses trailing zeroes and can introduce a second rounding decision. Formatting should work directly from the stored value.

## Guide

```rust
fn main() {
  let elapsed = 2.675;
  let rate = 0.375;
  println(f"{elapsed:.2f} s | {rate:.1%}");
  println(f"{12500:,.2f} {12500:.2e} {12500:.3g}");
  println(f"{-0.0001:.2f} {-0.0001:z.2f} {2.5:+08.2f}");
}
```

```text
2.67 s | 37.5%
12,500.00 1.25e+04 1.25e+04
-0.00 0.00 +0002.50
```

The stored value of `2.675` is slightly below the midpoint. The first field therefore prints `2.67`. The `z` option removes a negative sign when the displayed result rounds to zero. The last field uses an explicit plus sign and pads to eight positions.

A field such as `f"{2.5:x}"` is a type error. Use `value.hex()` for the [exact hexadecimal representation of a float](0062-hex-floats.md).

## Rules

Extend the [field grammar](0077-field-formats.md) with an optional `z` after the sign option and before `#`. A real presentation accepts `float`, `i32` or `int`. An integer is first converted to binary64 using the rules of `float(value)`. An integer with no presentation keeps its exact decimal format and still rejects precision and `z`.

| Presentation | Meaning of precision `p` |
| --- | --- |
| `f`, `F` | Exactly `p` digits after the decimal point. |
| `e`, `E` | One digit before the point, `p` digits after it and a signed exponent with at least two digits. |
| `g`, `G` | Round to `p` significant digits. Zero precision selects one significant digit. |
| `%` | Multiply the binary64 value by 100 in binary64, use fixed-point presentation and append a percent sign. |

- Each explicit presentation defaults to precision six. Round the exact binary64 value to the requested decimal place with ties to even. A field's sign, width and digits have no effect on the original value.
- For general presentation use the exponent `e` of the *rounded* scientific form. Select fixed point for `-4 <= e < p` and scientific notation otherwise. Drop trailing fractional zeroes and a redundant point unless `#` was requested. Alternate form retains significant zeroes and the point.
- A `float` with no presentation and no precision uses ordinary shortest display. With a precision, use the general rule with a fixed-point upper threshold of `p - 1`. Keep at least one fractional digit when using fixed point. Alternate form always keeps a decimal point.
- Preserve a negative sign on zero, including a rounded zero, unless the field uses `z`. Then use the normal sign rules for a positive value. A NaN is displayed without a negative sign. Positive and negative infinity retain their signs. Uppercase presentations capitalize `inf`, `nan` and the exponent marker. Percentage output includes the percent sign even for nonfinite results.
- Width includes all digits, signs, separators, the point, exponent and suffix. Default alignment is right. Commas or underscores group the whole decimal part in threes, including any zeroes inserted by `=` alignment with a zero fill. Leave the exponent and fraction ungrouped. Nonfinite words take ordinary padding without separators.
- Existing `!s` and `!r` conversions produce text before formatting. A numeric specification after such a conversion is a type error. Literal precision and width retain the existing bounds. Apply the 16 MiB byte limit to actual output. In particular, a very high precision for `g` can still give a short result.
- Constant evaluation, Wasm and CPython use the same rules. Preserve signs, field evaluation order, early exits and the distinction between a skipped expression and a type error.

## Alternatives and costs

The [Python presentation rules](https://docs.python.org/3/library/string.html#format-specification-mini-language) support both significant digits and decimal places. The existing [rounding operation](0074-round.md) remains useful when a program needs the numeric result. An intermediate rounded binary64 value can give a different decimal string, particularly at high precision. Compute the digits from the original value.

No finite binary64 value needs more than 1,074 fractional places to be exact. Limiting digit generation to that bound leaves only zero padding for larger requested precisions. This keeps the cost of generating significant digits bounded independently of the width.

## Compatibility

These rules accept previously rejected fields. Default interpolation, integer presentations, package lookup, source syntax outside fields and both public host interfaces stay unchanged. [RFC 0079](0079-complex-formats.md) extends the decimal rules to complex components. Locale-sensitive output and grouping the fractional part are outside this RFC.

## Verification

Compare fixed-point, exponential, general, percentage and default forms with supported Python versions. Include subnormal values, midpoint neighbors, changes of notation caused by rounding, signed zero, integer conversions, percentage overflow, nonfinite values and very high precision. Exercise short circuits, error locations, byte limits, typed constants across files, closures and clean builds. Run a complete example on both backends.

## Decision and evidence

Use the [shared decimal formatter](../runtime/src/scalar/format/real.rs) for constant evaluation and Wasm. Generate one rounded coefficient and use its exponent to select the final presentation. Native CPython bytecode uses [checked output sizing](../src/python/emit/limits.rs) before requesting exceptionally large precisions.

The [guide and conformance cases](../tests/conformance/real_formats.rs) cover the change of notation at a rounded threshold, integer conversion, skipped fields and evaluation order. The [host tests](../tests/fixtures/real_formats.goo) include saved closures, subnormals, percentage overflow and the byte limit. A differential run compared 397,680 outputs on each of five hosts, followed by 38 checks of high precision and output boundaries. The [batch report](../examples/batches.goo) formats a rate and its difference from a target.
