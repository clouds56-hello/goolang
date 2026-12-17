# RFC 0074 · Decimal rounding with ties to even

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Python primitives](../docs/primitives.md), [exact integer ratios](0061-integer-ratios.md), [hexadecimal floats](0062-hex-floats.md)

## Problem

A report may need to round a measurement to two places, a count to hundreds or a floating-point estimate to a whole number. Multiplying by a floating-point power of ten before rounding can change a decision at a halfway boundary. Converting a large integer to a float also loses low bits.

## Guide

```rust
const THOUSANDS: int = round(12500, -3);

fn main() {
  println(round(2.5), round(3.5), round(-2.5));
  println(2.5.round(0), 3.5.round(0));
  println(2.675 |> round(2));
  println(THOUSANDS, round(13500n, -3n));
}
```

```text
2 4 -2
2.0 4.0
2.67
12000 14000
```

When two answers are equally close, choose the one with an even final retained digit. At thousands, 12,500 rounds down to 12,000 and 13,500 rounds up to 14,000. The binary64 value written `2.675` is slightly below the exact decimal halfway point.

Use `round(x, 2)` for two places after the point. A precision such as `2.0` is a type error. Use `round(x)` for an integer result and `round(x, 0)` to keep a floating-point input as a float.

## Rules

- Provide `round(x)` and `round(x, digits)` as free calls, methods and pipeline stages. Evaluate each argument once, from left to right. A package definition or local callable takes precedence where ordinary built-ins permit it. The same numeric operation is available in scalar constant expressions.
- Accept `i32`, `int` and `float` inputs. With no precision or an explicit `None`, return the nearest `int`. With an `i32` or `int` precision, return `float` for a float input and `int` for either integer width. An `i32` result can exceed its original width when rounded to tens. For example `round(2147483647, -1)` yields `2147483650n`.
- For an integer precision `d`, select the nearest multiple of ten raised to `-d`. On an exact tie choose the even multiple. A negative precision rounds to the left of the point. Round from the exact stored value. A float result converts the selected multiple back to binary64 once. A zero float result keeps the sign of its input.
- Requesting an integer result from NaN or infinity fails. With integer precision, return nonfinite float values unchanged. Fail if rounding a finite float would overflow the float range. Invalid constants produce diagnostics unless evaluation short-circuits. Enforce the existing scalar size limit on integer results.
- Accept extreme precisions without constructing a power of ten whose size is dictated solely by the argument. An integer with nonnegative precision stays exact. A sufficiently coarse precision yields zero. For binary64, precision above 323 leaves every value unchanged, and below -308 every finite value rounds to signed zero.

## Alternatives and costs

[Python's `round`](https://docs.python.org/3/library/functions.html#round) supplies the rounding and return-type conventions. The [CPython float implementation](https://github.com/python/cpython/blob/3.14/Objects/floatobject.c) also treats very large precisions separately. Keeping an `i32` result would require trapping or wrapping valid inputs. Widening integer results agrees with `abs` and preserves the closest value.

Integer arithmetic on the exact ratio costs more than scaling by a float, but keeps halfway decisions independent of intermediate rounding. Integer results with many digits may require a large decimal divisor. Compare the requested precision with the input's magnitude before computing that divisor.

## Compatibility

The change introduces a built-in under an ordinary identifier. It adds one scalar operation shared by the compiler and WebAssembly runtime. CPython modules can use the native built-in with a guard for extreme integer precision. No generated Python source, new host functions or changes to package resolution are required.

## Verification

Compare live and folded results with CPython on ties, neighboring binary64 values, small and large magnitudes, extreme precisions, signed zero, subnormal numbers and exceptional inputs. Check result inference, user declarations, argument order and diagnostics. Verify both targets, shuffled declarations, the guide and example and repeatable builds.

## Decision and evidence

Adopt `round` for real numbers. Keep integer results exact by using `int`. The [shared scalar operation](../runtime/src/scalar/rounding.rs) works on integer ratios. The [CPython emitter](../src/python/emit/limits.rs) checks coarse precisions against the input bit length before calling the native operation. Both targets check the magnitude of an integer after rounding.

The [arithmetic tests](../runtime/src/scalar/tests.rs) check ties and their neighbors. [Language tests](../tests/conformance/round.rs) cover constant folding, evaluation order, closures, result inference, skipped expressions and failures. The [host fixture](../tests/fixtures/round.goo) covers stored binary64 values, decimal boundaries on large integers and magnitude limits. The [lap clock](../examples/laps.goo) exercises a carry into the next minute.
