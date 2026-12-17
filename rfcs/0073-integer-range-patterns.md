# RFC 0073 · Integer range patterns

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Nested matches](0016-nested-matches.md), [conditional bindings](0017-conditional-bindings.md), [alternatives](0027-pattern-alternatives.md), [list patterns](0038-list-patterns.md), [whole-value bindings](0072-at-bindings.md)

## Problem

A parser that accepts octets from an integer stream needs to check both bounds of every input. A classifier written with guards repeats those comparisons and needs a fallback even if the cases cover every possible integer. The compiler can check a partition expressed directly in the pattern.

## Guide

```rust
fn band(value: i32) -> str {
  match value {
    ..0 => "below",
    n @ 0..10 => f"single {n}",
    10..=99 => "double",
    100.. => "large",
  }
}

fn main() {
  for n in [-1, 0, 9, 10, 99, 100] {
    println(band(n));
  }
  let readings = [-2n, 0n, 7n, 100000000000000000000n];
  println([v for n in readings if let v @ 1..=9 = n]);
}
```

```text
below
single 0
single 9
double
double
large
[7]
```

The first arm accepts every negative integer. The next accepts zero through nine and gives the matched value the name `n`. The third includes 99. The fourth accepts 100 and everything larger.

The range `8..8` is empty. Use `8` to match just eight. In a list, `[..rest]` still names the rest. Write `[(..8)]` for a list containing exactly one integer below eight.

## Rules

- In `match`, `if let`, `while let`, `let ... else`, match guards and comprehension filters, allow `a..b`, `a..=b`, `..b`, `..=b` and `a..`. A lower bound is inclusive. A right bound is exclusive with `..` and inclusive with `..=`. An omitted end extends to the edge of the subject's domain. Use `_` for every value.
- Bounds are integer literals with an optional leading minus. Radix prefixes, digit separators and the `n` suffix keep their existing rules. Match an `i32` using ordinary literals in its signed range. An `int` subject accepts both ordinary and arbitrary-precision literals. Reject bounds that require a different type. A range applies to one integer, including an integer selected by a typed union pattern.
- Parse each range as a single pattern under `@`, `:` and `|`. Write `x @ 0..=255: i32` to bind an octet in the `i32` member. A bare `..` at the beginning of a list element still starts the rest. Use parentheses for a leading exclusive `..b` in that position. A trailing `a..` belongs to the lower bound and occupies one element.
- Reject empty or reversed intervals, missing operands of `..=`, repeated range operators, and ranges in unconditional binding positions. Apply the existing always-matches diagnostic to conditional patterns covering the whole domain. Keep the ordinary value semantics, guard order and evaluation count. The syntax for expressions, iterators, slices and struct rests stays unchanged.
- A later arm is reachable when it covers at least one input outside the union of earlier unguarded arms. Overlapping intervals, singleton literals and alternative branches all participate. A guard may fail and gives no coverage to later arms. For an incomplete partition, give a missing value in the diagnostic, including in nested patterns.

## Alternatives and costs

The [Rust reference](https://doc.rust-lang.org/reference/patterns.html#range-patterns) provides the five range forms. Goolang limits the bounds to integer literals. Names already introduce bindings, and evaluating constants in bounds would need separate resolution rules. Keep using guards for dynamic limits and floating-point comparisons.

Intervals can be checked with comparisons on both targets. Expanding one arm into a literal per value would fail on large or open ranges. Check coverage using interval boundaries. Nested partitions can still produce many combinations, so charge the existing coverage budget for that work.

## Compatibility

No currently valid pattern uses a range expression. The Rust syntax API gains an integer range variant. Programs need no new runtime interfaces. Compilation still resolves the package independently of declaration order.

## Verification

Compare the guide and example with ordinary inequality tests. Check signed extremes, large integers, equal endpoints, one-sided ranges, empty intervals, adjacent arms, overlapping guarded alternatives, typed members, lists, recursive data, effects and captures. Compare coverage against small enumerated domains and inspect concrete missing cases. Check compiler limits, package permutations, both output formats and clean-build reproducibility.

## Decision and evidence

Adopt integer range patterns with literal bounds. Retain the list rest at the start of an element and use grouping to resolve the one ambiguity. The [checker](../src/check/patterns/integers.rs) uses half-open intervals and explicit domain edges to handle inclusive maxima. The [coverage search](../src/check/patterns/coverage/integers.rs) merges runs for integer subjects and partitions a nested field only at relevant boundaries.

The [coverage tests](../tests/range_patterns.rs) compare reachability and missing values against enumeration for both integer types, tuples and lists. The [execution tests](../tests/conformance/range_patterns.rs) exercise recursive data, typed unions, list suffixes, guard order and captures. The [host fixture](../tests/fixtures/range_patterns.goo) checks comparisons near the signed limits and the 128-bit boundary. The [grades example](../examples/grades.goo) includes tests for each transition.
