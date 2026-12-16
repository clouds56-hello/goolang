# RFC 0061 · Real numbers and exact integer ratios

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Scalar values](0009-python-primitives.md), [destructuring](0015-destructuring.md), [integer bits](0060-integer-bytes.md)

## Problem

A stored float can be slightly above or below the decimal number written in a program. Rounding it to text or truncating it to an integer hides that difference. A program doing exact arithmetic needs access to the stored fraction. Mixed numeric code also needs a consistent way to ask if a value is a whole number and read its components.

## Guide

```rust
fn main() {
  let (n, d) = 0.1.as_integer_ratio();
  println(n, d, n * 10 == d);
  println((-3.75).as_integer_ratio(), 42.as_integer_ratio());
  println(3.0.is_integer(), is_integer(3.5), 9n |> is_integer);
  let x = -7;
  println(x.real, x.imag, x.conjugate());
}
```

```text
3602879701896397 36028797018963968 false
(-15, 4) (42, 1)
true false true
-7 0 -7
```

Use the integer pair for exact comparisons. Dividing two `int` values gives a `float` and can round the result. `(2j).as_integer_ratio()` fails to type-check. Select a component such as `(2j).imag` first.

## Rules

- `is_integer()` returns `bool`. It is true for all `i32` and `int` values and for finite `float` values with no fractional part. Both signs of zero pass. Infinities and NaNs fail the predicate.
- `as_integer_ratio()` returns a tuple of type `(int, int)`. For an integer `x` it returns `(int(x), 1n)`, preserving every bit. For a finite float it returns the exact binary value as a reduced fraction with a positive denominator. Both signs of zero give `(0n, 1n)`. Nonfinite inputs produce a runtime error.
- Integers also expose `numerator` and `denominator` as individual `int` fields. The pair `(x.numerator, x.denominator)` equals `x.as_integer_ratio()` for any `i32` or `int`. On a float, use the ratio method.
- For `i32`, `int` and `float`, the `real` field and `conjugate()` method return the value unchanged. The `imag` field gives zero in the same type, with a positive sign for float zero. Preserve existing behavior for `complex`, whose two fields are floats. The two new queries require a real number. `bool` remains a separate type.
- Free functions, dot calls and pipes use the same signatures. Evaluate the numeric operand exactly once, even if the result is known from the type. Keep user-declared names, fields and methods ahead of built-in calls according to the usual lookup rules.
- Scalar constants support `is_integer`, `real`, `imag`, `numerator`, `denominator` and `conjugate`. Tuple results use ordinary value expressions, destructuring, selection and display. The permitted types of package constants stay unchanged.
- Use the existing tuple ABI. Keep both integers live as long as their tuple is reachable. No new host data representation is required.

## Alternatives and costs

A decimal approximation needs an arbitrary precision policy. The [Python ratio convention](https://docs.python.org/3.14/library/stdtypes.html#float.as_integer_ratio) gives an unambiguous result for every finite binary64 value. A 64-bit denominator would fail for small magnitudes. The denominator for the least positive subnormal is `2 ** 1074`. A single pair of arbitrary-precision integers covers both integer and floating-point inputs. A negative zero has no distinct rational representation, so read the original value for its sign.

During prototyping, the [individual integer properties](https://docs.python.org/3.14/library/numbers.html#numbers.Integral) proved useful in scalar initializers. Expose each component as an `int` so fixed-width inputs and arbitrary-precision ones agree with the tuple type.

## Compatibility

The extra methods and fields extend the existing numeric types. Complex values retain their existing operations. Package functions, record fields and user-defined methods with these names remain available. No conversion between integers and floats is implicit in component access.

## Verification

Run the guide and test exact ratios over the full range of finite binary64 exponents. Cover both zero signs, subnormal values, NaNs, infinities, values above the range of exact binary64 integers, named collisions, side effects and type errors. Check tuple lifetime and host encodings, then compare artifacts across reordered packages and compiler builds.

## Decision and evidence

Use an ordinary pair of `int` values and give each integer a denominator of one. Reuse the existing binary64 representation for decomposition. The [conformance tests](../tests/conformance/ratios.rs) run the guide and check subnormals, signed zero, invalid ratios, constants, inference, side effects and shadowing. The [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) tests cover both signs and representative significands for every finite exponent. Wasm keeps saved pairs across collections, then releases them. The [sampling example](../examples/sampling.goo) compares exact and rounded frame times.
