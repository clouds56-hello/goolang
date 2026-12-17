# RFC 0009 · Python scalar values

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Language core](0002_language_core.md), [target interfaces](0003_targets.md), [constants](0006_public_constants.md) and [managed values](0008_managed_values.md)

## Problem

A Python host needs to exchange large integers, real and complex numbers, raw bytes and the absence of a value without encoding everything as strings. Portable code needs the same operations when running outside CPython.

## Guide

```rust
fn main() {
  let amount: int = 1_000_000_000;
  let exact = amount ** 3;
  let z = 3.0 + 4j;
  let raw = b"goo\x00";
  println(exact, -7n % 3, floor_div(-7n, 3));
  println(z.real, z.imag, abs(z), 7n / 2);
  println(raw.len(), raw[0], "海".encode().decode());
  println(label(None), label(42n));
}

fn label(x: int | None) -> str {
  if x is None { "missing" } else { str(x) }
}
```

The program prints

```text
1000000000000000000000000000 2 -3
3.0 4.0 5.0 3.5
4 103 海
missing 42
```

`2j < 3j` is a type error. Use an explicit projection such as `z.real` or `abs(z)` to choose an ordering.

## Rules

- The [Python built-in types](https://docs.python.org/3/library/stdtypes.html) guide the value semantics. Keep `bool` and Unicode `str`. Add `int` for arbitrary-precision signed integers, `float` for binary64, `complex` for pairs of binary64 components, `bytes` for immutable octets, and `None` for the single value `None`. `NoneType` is a spelling of its type. Unit `()` remains separate in the type system. `Option::None` keeps its existing enum tag.
- Plain integer literals in range still default to `i32`. Larger magnitudes infer `int`. A trailing `n` or an `int` context selects arbitrary precision even for small literals. Preserve `-2147483648` as a valid `i32`. `i32` retains the existing wrapping and truncating operators. Combine numeric operands in order of increasing precision and range of operations, `i32`, `int`, `float`, `complex`. Mixed comparisons retain the exact integer for comparison with a real value. Variables keep their declared types. Use explicit conversions when assigning across types. Booleans require explicit conversion to numbers.
- Use decimal points and exponents for `float` and a trailing `j` for imaginary values. Use `b"..."` with ASCII characters and `\xHH` escapes for bytes. These extend Goolang's double-quoted syntax with [Python literal forms](https://docs.python.org/3.14/reference/lexical_analysis.html). A decimal point may immediately precede the exponent or imaginary suffix as in `1.e2` and `3.j`. Preserve method calls like `1.e2()`, range tokens, tuple projections and `//` comments.
- Support arithmetic, equality and real ordering. `/` involving `int` produces a `float` when both operands are integers. `floor_div` rounds toward negative infinity. Remainder with `int` or `float` follows the divisor. Division by zero fails. `int` also supports unbounded bit operations and nonnegative shifts. `**` is right-associative integer exponentiation with a nonnegative exponent and an `int` result. `complex` supports `+`, `-`, `*`, `/`, equality, `.real`, `.imag` and `.conjugate()`.
- Support explicit [numeric conversions](https://docs.python.org/3.14/library/functions.html), `bool`, `str`, `abs`, and checked `i32` conversion. Decimal text accepts the [Unicode 16.0 decimal digit groups](https://www.unicode.org/versions/Unicode16.0.0/core-spec/chapter-4/) on both backends. Numeric literals and numeric conversions from bytes use ASCII digits. Preserve lowercase boolean display. `bytes` supports addition, comparison, repetition, length, indexing, iteration and checked `get`. Byte elements and indexes use `i32`. `bytes(xs)` checks that each `int` or `i32` list element fits an octet. Negative indexes fail. `str.encode()` and `bytes.decode()` convert strict UTF-8. Invalid input fails on both targets.
- Type-check and fold pure scalar operations in constants using the same rules, independently of declaration order. Use the ordinary overload, pattern and union rules. `None` as a pattern can select the missing member of a union.
- After an `if x is T` guard with exactly one continuing branch, an immutable local retains the narrowed type from that branch through the remainder of the block. This includes an early return on `None`. Mutable bindings retain their declared type. Projections come from the original binding even if a branch shadows its name.
- Emit native CPython objects directly, using the appropriate [marshal representation](https://github.com/python/cpython/blob/3.14/Python/marshal.c). Keep the [WebAssembly interface](../docs/targets.md) self-contained and use managed storage for variable-size values. No source-level memory annotations are required.

## Alternatives and costs

Changing every literal to an unbounded integer would change the results of existing `i32` programs. An explicit suffix and contextual typing keep that cost local. Native CPython operations and a linked WebAssembly implementation require differential tests. Floating-point rounding and resource limits deserve separate coverage.

## Compatibility

Existing `i32` operations, range syntax and package rules stay intact. A formerly rejected unannotated integer outside the signed 32-bit range now infers `int`. An explicit `i32` annotation still rejects it. The new primitive names become built-in types.

## Verification

Execute the guide and package-order permutations on both targets. Exercise negative and very large integers, real and imaginary values, mixed comparisons, byte escapes and decoding, singleton narrowing, primitive patterns, generic data, bad operands, arithmetic failures and checked conversions. Inspect Python types on import and call a pure WebAssembly library from independent hosts.

## Decision and evidence

Adopt explicit primitive types and preserve the existing fixed-width defaults. During verification a guard leaving the function on `None` still required a redundant `else`. The rules now retain the type of the sole continuing branch. [Primitive conformance tests](../tests/conformance/primitives.rs) exercise the guide, guard exits and failure cases. In testing, native mixed complex arithmetic and handling of nonfinite components differed across CPython versions. Promote real operands to a complex pair with imaginary part `+0.0` before arithmetic. Multiply by the ordinary component formula. Divide using the ratio of the smaller divisor component to the larger one by magnitude. [Bytecode helpers](../src/python/emit/complex.rs) and the [shared evaluator](../runtime/src/scalar/numbers.rs) follow those same formulas. Comparisons keep exact integer operands. Match coverage treats both signs of zero as equal. [Package permutations](../tests/order.rs) include forward references from primitive constructors. The [CPython](../tests/python.rs) and [Wasm](../tests/wasm.rs) suites check native exports. See the [guide](../docs/primitives.md) for conversions and the [target limits](../docs/targets.md#resource-behavior) for large values.
