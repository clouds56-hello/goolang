# RFC 0079 · Complex numbers in interpolated strings

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Python scalar values](0009_python_primitives.md), [Field formats](0077_field_formats.md), [Real number formats](0078_real_formats.md)

## Problem

A table of complex readings needs two precision decisions and a consistent separator. Formatting the two components by hand can introduce a second sign in front of a negative imaginary part, or leave a minus sign on a reading that rounds to zero. A single field can apply the same precision to both parts and align the complete value.

## Guide

```rust
fn main() {
  let reading = complex(3.125, -0.0001);
  println(f"|{2j:>8} | {2j:.2f}");
  println(f"{reading:.2f} | {reading:+z.2f}");
  println(f"{complex(1200, -35):,.1f}");
}
```

```text
|      2j | 0.00+2.00j
3.12-0.00j | +3.12+0.00j
1,200.0-35.0j
```

Choose an explicit presentation such as `.2f` for a table that always shows both components. Leave the presentation off to keep the usual compact spelling. Add `z` to normalize a negative zero independently in each component after rounding.

`f"{2j:.1%}"` is a type error. A percentage applies to a real quantity. To show the magnitude as a percentage, use `f"{abs(2j):.1%}"`.

## Rules

Accept `complex` in a field with no presentation or with `f`, `F`, `e`, `E`, `g` or `G`. Apply the [real presentation rules](0078_real_formats.md) independently to each displayed component, with the following details.

- With an explicit presentation always display both parts, with a mandatory sign on the imaginary part and a trailing lowercase `j`. Omit parentheses. For example, `f"{2j:g}"` produces `0+2j`.
- Without a presentation, use the compact layout of `str`. When the real component is positive zero, show only the imaginary component and `j`. Otherwise show both parts in parentheses, including when the real part is negative zero. Select the layout from the original bits before applying `z`.
- In this compact layout an omitted precision uses shortest digits without a redundant `.0`. With a precision, use the significant digits and notation thresholds of `g`. For example, `f"{complex(100, 2):.3}"` yields `(100+2j)`. The `#` flag keeps a decimal point and any requested trailing zeroes.
- The sign option applies to the first visible component. The second always starts with a plus or minus sign. The `z` option applies after rounding each part. A NaN follows positive sign rules. Uppercase presentations capitalize nonfinite words and exponent markers.
- A comma or underscore groups the whole digits within each part. Width, fill and alignment apply once to the complete result, including the sign, `j` and any parentheses. The default is right alignment. Reject a zero fill, `=` alignment and percentage, integer or text presentations. After `!s` or `!r`, text rules still apply.
- Evaluate the input once. A skipped expression keeps its normal checking rules. The complete field uses the same 16 MiB UTF-8 budget as other displays. Count only visible components, including the case where a nonfinite value prints just a few letters even with a very large requested precision.

## Alternatives and costs

Two separate real fields give different precisions when needed. A single complex field removes duplicate sign and alignment logic from ordinary tables. The [Python rules](https://docs.python.org/3/library/string.html#format-specification-mini-language) also permit compact display or explicit two-part notation. Preserving the sign bit of a real zero when choosing the layout avoids changing existing display behavior.

Repeating padding while formatting both parts could allocate two oversized strings before discovering that the field cannot fit. Compute the length of the complete unpadded value using bounded decimal digits and a count of the remaining zeroes. Only then materialize any long runs of padding.

## Compatibility

The change accepts additional fields without changing the calling convention, existing arithmetic, default interpolation or the formatting of real numbers. The long form does not alter the numeric value stored in a constant, binding or captured variable.

## Verification

Compare supported Python versions for signed zeros, omitted precision, notation changes, infinities, NaNs, grouping and non-ASCII fill. Test constants across files, captures held through collection, skipped expressions, error spans and the combined byte budget. Include oversized, single-component and nonfinite cases. Run both targets and compare fresh builds.

## Decision and evidence

Adopt one field for a complete complex number. The [component formatter](../runtime/src/scalar/format/real.rs) records long runs of zeroes by length. For a large precision that preserves trailing zeroes, the [native bytecode emitter](../src/python/emit/limits.rs) measures a short preview to determine the combined cost before allocating the field.

The [conformance tests](../tests/conformance/complex_formats.rs) cover notation, constants, early exits and rounding. The [host fixture](../tests/fixtures/complex_formats.goo) exercises retained closures, sign bits, nonfinite inputs and the combined output limit. A differential run compared 551,360 complex fields and 39 precision boundaries on each of five hosts. The [signal example](../examples/phasors.goo) adds complex numbers and displays the resulting amplitude.
