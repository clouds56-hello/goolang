# RFC 0004 · Generic data and recoverable errors

**Status** Implemented, extended by [0139](0139-type-parameter-defaults.md)
**Opened** 2026-12-16
**Related work** [Expressions, data and dispatch](0002-language-core.md)

## Problem

A list lookup can fail for ordinary inputs. Callers need a typed way to handle missing values. The same approach should work for a list of names, a list of integers, and a user-defined structure. The initial function type parameters already express the desired relationship between inputs and outputs.

## Guide

```rust
struct Pair<T> { left: T, right: T }

fn first_two<T>(xs: [T]) -> Option<Pair<T>> {
  let left = xs.get(0)!;
  let right = xs.get(1)!;
  Option::Some(Pair { left, right })
}

fn main() {
  let values = [8, 13, 21];
  match first_two(values) {
    Option::Some(pair) => println(pair.left + pair.right),
    Option::None => println("too short"),
  }
}
```

This prints `21`. With a single input element, the second lookup propagates `None` and the program prints `too short`. A standalone `let x = Option::None;` infers the singleton. Use `let x: i32? = None;` to give it a nullable integer type.

## Rules

- The syntax `struct Pair<T>` and `enum Event<T, E>` binds type parameters in the fields of each definition. All type arguments are required in type positions. Type argument lists nest, including adjacent closing angle brackets.
- Struct and enum identities include their type arguments. Constructors infer arguments from the expected type and supplied fields. A nullary variant can use the surrounding annotation. There is no implicit default for an unconstrained parameter. Generic function inference also descends into named data.
- The prelude supplies `Option<T>` as an alias for `T | None`, also written `T?`. The constructors and patterns `Some(value)` and `None` are shorthand for presence and absence. See [RFC 0298](0298-nullable-values.md). `Result<T, E>` is a tagged enum with `Ok(T)` and `Err(E)`.
- `get(xs, i)` and `xs.get(i)` take a list or string and an `i32`. Out-of-bounds indices yield `Option::None`, including negative indices. In-bounds indices yield `Option::Some` of the element or one Unicode scalar as a string. Direct indexing keeps its trapping behavior.
- The postfix operator `!` evaluates its operand once. On `Some` or `Ok` the expression yields the payload. On `None` or `Err` it returns the failure from the enclosing function or lambda immediately. The enclosing return type must be known, with the same wrapper and, for results, the same error type. The success type may differ.
- Erase type parameters after checking. Generic fields occupy one value slot in either backend. No type-dependent dispatch can occur inside a generic body unless its parameter type is known there.

## Alternatives and costs

Explicit matching alone is adequate for a single lookup. Several dependent lookups add indentation and duplicate failure arms. The Rust-inspired postfix form keeps the failure path local to each operation. It introduces an early exit that the checker and both backends must preserve. The concrete prelude limits the set of eligible types and keeps the rule easy to check.

## Compatibility

Packages with their own declarations named `Option` or `Result` must rename them or use the prelude. Existing uses of partial indexing remain valid.

## Verification

Run the example on both targets, including a missing element. Exercise nested constructors, recursive enums, inference across a package, safe Unicode indexing, and the return of an error with a different success type. Reject missing arguments, mismatched fields, unrelated error types and `!` outside an eligible return context.

## Decision and evidence

The [checker tests](../tests/check.rs) verify inference and reject invalid propagation. The [conformance tests](../tests/conformance.rs) exercise nested data and typed failure. The [decimal package](../examples/decimal/src/main.goo) demonstrates error propagation across functions.
