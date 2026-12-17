# RFC 0067 · Modular powers

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Python primitive values](0009-python-primitives.md), [scalar limits](0012-scalar-expansion.md), [paired division](0066-divmod.md)

## Problem

Consider the last three digits of `7 ** 1000000000`. Constructing the full number would exceed the scalar limit. Only the remainder modulo 1000 matters. Repeatedly reducing the intermediate powers keeps the calculation small. Working backwards in a cycle also needs an inverse when one exists.

## Guide

```rust
const LAST: int = pow(7, 1000000000, 1000);

fn main() {
  println(LAST, 7.pow(5, 1000));
  println(pow(3, -1, 11), 3 |> pow(-2, 11));
  println(pow(2, 4, -7), pow(0, 0, -7));
  println(pow(2, 10), 2 ** 10);
}
```

```text
1 807
4 5
-5 -6
1024 1024
```

Four is the inverse of three modulo eleven because `3 * 4` leaves a remainder of one. An exponent of `-2` squares that inverse, giving `16 % 11`.

## Rules

- Extend the built-in `pow` with a third positional argument. The base, exponent and modulus must each be an `i32` or `int`. The result is `int`. Reject calls such as `pow(2, 3.0, 5)` during type checking. Evaluate arguments once from left to right. Keep the usual precedence for user declarations and the ordinary receiver and pipe call forms.
- The modulus `m` must be nonzero. When `m` is `1` or `-1`, the result is always zero. A nonzero result has the modulus's sign, with a magnitude strictly smaller than `abs(m)`, as in [`divmod`](0066-divmod.md).
- For exponent `e >= 0`, return the mathematical integer power reduced modulo `m`. This includes `0 ** 0 == 1`. A negative exponent uses the modular inverse of the base raised to `-e`. If the base and modulus have a common factor greater than one, no inverse exists and the call fails. An inverse of zero modulo a unit follows the unit rule.
- Do the calculation with arbitrary precision and reduce during exponentiation. Apply the [existing size limit](0012-scalar-expansion.md) to the result. Never narrow the exponent or negate it in fixed-width arithmetic.
- Direct calls and receiver calls are scalar constant expressions. Only evaluate a constant operation on a live path. Check operand types on all paths. Zero modulus and missing inverses fail at compile time in a live constant and at runtime in an ordinary expression.

## Alternatives and costs

[Python's three-argument `pow`](https://docs.python.org/3.14/builtins/functions.html#pow) gives a familiar spelling. Writing `(a ** e) % m` first constructs the full integer power and rejects negative exponents. A separate operator for modular arithmetic would require a precedence rule. A third argument leaves the expression grammar unchanged.

Time depends on the bit lengths of the exponent and the modulus. The ordinary scalar size limit bounds output size. It gives no fixed execution time for large computations.

## Compatibility

Two-argument `pow` and `**` keep their existing nonnegative integer exponent rule. The compiler and the Wasm runtime share Rust arithmetic. CPython bytecode calls the native built-in. No new global names or keywords are required.

## Decision and evidence

Use the existing call syntax and [repeated squaring](../runtime/src/scalar/numbers.rs). Reducing after each product avoids constructing an unbounded power. A small signed representative also keeps small products inexpensive when the modulus is large. The [rotation example](../examples/rotation.goo) uses an inverse in a package constant. The [language tests](../tests/conformance/modular_powers.rs) cover both arities and skipped branches. The [host fixture](../tests/fixtures/modular_powers.goo) covers every combination of `i32` and `int` on [Wasm](../tests/wasm.rs) and [Python](../tests/python.rs).

## Verification

Run the guide and compare all eight integer input signatures with native Python. Check both signs, zero exponents, unit moduli, inverses and failures, the fixed-width minimum, huge exponents, scalar limits, order of side effects, unchanged two-argument behavior, declaration order and collection of returned integers. Include a runnable example and compare fresh builds of all examples.
