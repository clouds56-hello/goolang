# RFC 0002 · Expressions, data and dispatch

**Status** Implemented, pipe syntax superseded by [0083](0083-uniform-calls.md)
**Opened** 2026-12-16

## Problem

A small language should make typed data transformations easy to read. Functions should also feel familiar to Rust programmers who use explicit loops and mutation.

## Guide

```rust
type Reading = i32 | str;

multi fn scale(x: i32) -> i32 { x * 2 }
multi fn scale(x: bool) -> i32 { if x { 1 } else { 0 } }

fn score(input: Reading) -> i32 {
  match input {
    n: i32 => scale(n),
    text: str => text.len(),
  }
}

fn main() {
  let bonus = scale(true);
  let total = [1, 2, 3]
    .map(n => score(n) + bonus)
    .fold(0, (sum, n) => sum + n);
  println(total);
}
```

The three scores after adding the bonus are 3, 5 and 7. This prints `15`. Removing the `str` arm makes the match non-exhaustive. Add an arm for the missing case or a final wildcard.

## Rules

- Use Rust-style braces, typed function signatures, immutable `let`, opt-in `mut`, explicit statement terminators and expression-valued blocks. An omitted result type means `()`. Conditions must be `bool`.
- Evaluate operands and call arguments left to right. `&&` and `||` short-circuit. `value.f(x)` passes the value once as the first argument. `value.f()` is the unary form.
- `type` aliases are transparent. A union accepts its member types with a runtime tag. A typed match pattern binds the payload at the selected type. Check exhaustiveness, ignoring guarded arms for coverage.
- Named structs and enums are nominal. Values are immutable. Lists are homogeneous. Functions can be passed as values. Arrow lambdas capture values at construction and infer parameter types from context when available.
- A function with multiple implementations requires `multi fn` on every candidate. Use the most specific applicable parameter signature under [RFC 0307](0307-multiple-dispatch.md). Reject duplicate signatures and ambiguous calls. A result type alone cannot select an overload.

## Alternatives and costs

The syntax borrows Rust's block expressions, Scala's arrow functions and collection operations, and TypeScript's unions. A runtime dispatch system like Rakudo's offers different trade-offs for open-ended overload sets. Goolang's closed package permits static selection, making the same call possible on both backends. Tagged unions require extra storage. An explicit enum is still useful when several cases carry the same type.

## Compatibility

These are initial language semantics. They imply no source or binary compatibility with their influences.

## Verification

Compile and run the guide on each backend. Exercise closures, dispatch, control flow, union members and short-circuit side effects. Reject type errors, ambiguous calls, missing patterns and writes to immutable bindings during checking.

## Decision and evidence

The [checker suite](../tests/check.rs) tests local scope and rejection cases. The [conformance suite](../tests/conformance.rs) verifies evaluation order and data operations on both targets. [RFC 0007](0007-union-dispatch.md) specifies union conversions and overload specificity in detail.
