# RFC 0081 · Shift and power assignments

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Core operators](0002-language-core.md), [Python scalars](0009-python-primitives.md), [Expansion limits](0012-scalar-expansion.md), [Indexed updates](0080-indexed-updates.md)

## Problem

Building a bit field routinely combines a shift and a mask. `flags |= bits;` already evaluates the destination once. A shift still requires repeating it, which can also repeat a computed index. Integer powers have the same gap.

## Guide

```rust
fn main() {
  let mut header: bytearray = b"\x12\xc0";
  let mut word = header[0];
  word <<= 8;
  word |= header[1];
  header[1] >>= 6;
  println(f"{word:#06x} {header.hex()}");

  let mut sizes = [2n, 3n];
  sizes[0] **= 8;
  sizes[1] **= 2 ** 3;
  println(sizes);
}
```

```text
0x12c0 1203
[256, 6561]
```

The first two bytes form a 16-bit value. Shifting the second byte six places to the right extracts the two most significant bits. In the final update the exponent is `2 ** 3`, so the second size becomes `3 ** 8`.

`let mut x = 2; x **= 3;` fails because `x` is an `i32` and power produces an `int`. Use `let mut x = 2n;` or declare the destination as `int`.

## Rules

- Add `<<=`, `>>=` and `**=` to the assignment operators. Each spelling must be contiguous. As with `+=`, the complete statement needs a semicolon. An assignment cannot appear as the operand of another expression.
- Use a mutable local or a [single indexed destination](0080-indexed-updates.md). Evaluate its existing value once before evaluating the right operand. A bad index or missing key fails before the right side runs. An exit on the right skips the write. Captured values and views retain their earlier contents.
- Apply `<<`, `>>` or `**` to the saved value and the complete right expression. A power on the right retains normal right associativity. The result must fit the destination type with the usual assignment rules.
- With two `i32` operands, shifts use the low five bits of the count. Left shift wraps and right shift extends the sign bit. An `int` operand gives an `int` result, with a nonnegative shift count. Very large right shifts preserve the sign. A zero left operand can stay zero even for a very large nonnegative count.
- Exponentiation requires integer operands. Reject a negative exponent when evaluated. Keep the existing bounds for large integer results, including the checks for bases `0`, `1` and `-1`. A byte-array write must fit a byte after evaluating the operation.
- Adjacent angle brackets in a type retain their meaning. For example, `let x: Option<Option<i32>>=Option::Some(Option::None);` remains valid. Keep `==` and `=>` intact immediately following a type. Treat the optional gap between a type and its initializer consistently inside formatted fields.

## Alternatives and costs

Adding a single token for `>>=` requires the type parser to split it again between two closing angles and an initializer. A parser can instead recognize an operator followed by an adjacent equals sign at the end of an assignment target. The existing grammar and source spans distinguish this from a type, an equality comparison or a match arrow.

An implicit narrowing conversion for `**=` would introduce a separate overflow rule. Keeping the ordinary binary result type lets a programmer choose a checked narrowing explicitly with `i32(x ** n)`.

## Compatibility

These compound statements were previously rejected. Fix an existing inconsistency for a comparison, match arrow or formatted conditional binding immediately after an odd number of closing type angles. The compact spellings have the same meaning as the spaced ones. The existing optional binary operator in assignment syntax carries the three new cases. No new runtime operation, target instruction or dependency is required.

## Verification

Compare direct and indexed operators with their expanded versions on both targets. Exercise signed and out-of-range shifts, right-associated powers, byte overflow, bad targets, early exits, nested generic types and code compiled in different declaration orders. Verify generated outputs, including applications built before the grammar extension.

## Decision and evidence

The [parser](../src/parser.rs) recognizes the two-character operator and the adjacent equals sign together in an assignment statement. The [assignment checker](../src/check/assignment.rs) explains when a result requires an `int`. All three forms reuse the ordinary binary operations and the existing destination checks.

The [executable cases](../tests/conformance/shift_assignments.rs) check evaluation order, skipped writes, signed shifts, powers, byte limits and adjacent type arguments. The [host fixture](../tests/fixtures/shift_assignments.goo) also covers wide integer inputs and saved byte arrays. Five hosts each matched 196,608 generated arithmetic results. Compiling 1,200 older functions produced 48 byte-identical binaries. The [variable-length integer example](../examples/varints.goo) packs and unpacks unsigned integers up to and beyond 64 bits.
