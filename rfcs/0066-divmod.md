# RFC 0066 · Paired quotient and remainder

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Python primitive values](0009-python-primitives.md), [scalar limits](0012-scalar-expansion.md), [integer ratios](0061-integer-ratios.md)

## Problem

Splitting a duration into days and minutes requires both a quotient and a remainder. Calling the operations separately can evaluate an input twice. It can also mix floor division with the fixed-width remainder rule, which assigns the wrong sign to the minutes for dates before day zero.

## Guide

```rust
fn main() {
  let (day, minutes) = divmod(-1, 1440);
  let (hour, minute) = minutes.divmod(60);
  println(day, hour, minute);
  println(-7 / 3, -7 % 3, divmod(-7, 3));
  println(7 |> divmod(-3), divmod(9, 2.5));
}
```

```text
-1 23 59
-2 -1 (-3, 2)
(-3, -2) (3.0, 1.5)
```

The minute before day zero is minute 59 of hour 23 on day -1. The ordinary `i32` operators still truncate toward zero.

## Rules

- The built-in `divmod(a, b)` takes two positional arguments. Evaluate the dividend and divisor once, in that order. Accept the method and pipe forms under the usual resolution rules. User functions, locals, fields and methods retain their precedence.
- Two integer operands, including `i32`, produce `(int, int)`. For a nonzero divisor the pair `(q, r)` satisfies `a == q * b + r` exactly. The quotient rounds down. The remainder is zero or has the divisor's sign, and its magnitude is strictly less than the divisor's magnitude. Thus `divmod(-2147483648, -1)` yields `(2147483648, 0)`.
- With at least one `float`, convert the other real operand to binary64 and return `(float, float)`. Use the same adjustment as `floor_div` and floating-point `%`. Derive the quotient from the remainder to preserve agreement near exact multiples. For example, `divmod(1.0, 0.1).0` is `9.0`. A zero remainder has the divisor's sign. A zero quotient has the sign of the corresponding true division. Keep the existing behavior for infinities and NaNs.
- Reject a wrong arity or non-real argument during checking. Examples include `divmod(4)`, `divmod(true, 2)` and `divmod(1j, 2)`. A zero divisor, including negative zero, fails at runtime. A required float conversion outside the finite range or an integer result above the scalar limit also fails.
- Both fields use ordinary tuple semantics. They support patterns, selection, comparison and calls through the host interface. As with `as_integer_ratio`, the tuple is a runtime value and the package constant grammar stays scalar.

## Alternatives and costs

[Python's divmod](https://docs.python.org/3.14/builtins/functions.html#divmod) returns a pair, with a [rounding rule near multiples](https://docs.python.org/3.14/reference/expressions.html#binary-arithmetic-operations) for floating-point inputs. An `i32` result would lose a valid quotient at the lower boundary. Computing the two answers independently would repeat a potentially large integer division. Use one division and keep the ordinary tuple layout.

## Compatibility

No new keywords or operators. Existing `/`, `%` and `floor_div` expressions retain their results. Store both fields before exposing the tuple to the collector. The Python target can call the native operation directly.

## Decision and evidence

Use [paired arithmetic](../runtime/src/scalar/numbers.rs) and widen integer results so the floor rule holds across the entire `i32` range. The [minute offset example](../examples/minutes.goo) demonstrates negative offsets. The [conformance tests](../tests/conformance/divmod.rs) cover all type pairs and evaluation order. Both [Wasm](../tests/wasm.rs) and [Python](../tests/python.rs) exercise the same [exported functions](../tests/fixtures/divmod.goo), including collection and result limits.

## Verification

Run the guide, check all nine input type pairs and test both signs around exact multiples. Compare arbitrary-precision results against independent integer identities and native Python. Include signed zeros, infinities, NaNs, subnormals, conversion limits, invalid inputs, ordering, name resolution, garbage collection and byte-for-byte reproduction of examples.
