# RFC 0015 · Destructuring bindings

**Status** Implemented, extended by [0138](0138-exhaustive-bindings.md)
**Opened** 2026-12-16
**Related work** [Expressions and data](0002-language-core.md), [generic data](0004-generic-data.md), [collections](0010-keyed-collections.md)

## Problem

A loop over dictionary items has to name the entire tuple and refer to `pair.0` and `pair.1`. Unpacking a returned tuple or struct requires a similar series of temporary locals. An enum payload may itself contain a tuple.

## Guide

```rust
fn main() {
  let counts = {"pear": 2, "fig": 1};
  for (name, count) in counts.items() {
    println(name, count);
  }
  let row = Row { key: "total", data: (3, 2) };
  let Row { data: (mut n, bonus), key } = row;
  n += bonus;
  println(key, n, row.data.0);
  match counts.items().get(0) {
    Option::Some((name, _)) => println(name),
    Option::None => println("empty"),
  }
}

struct Row<T> { key: str, data: T }
```

The program prints

```text
pear 2
fig 1
total 5 3
pear
```

`let (name, count) = (1, 2, 3);` fails because the tuple has three fields. Write `let (name, count, _) = (1, 2, 3);` to ignore its last field.

## Rules

- Accept a name, `_`, a tuple or a named struct pattern in `let` and `for` bindings. Patterns nest. Evaluate the initializer once, in the outer scope, before introducing names. A loop binds its pattern afresh for each item. Matching `counts.items()` destructures key-value pairs. Iterating `counts` itself continues to yield keys.
- `(x)` groups a pattern. `(x,)` binds a one-element tuple. `()` matches unit. Tuple arities must match exactly unless a [rest pattern](0121-tuple-rest-patterns.md) accounts for the remaining fields. A type annotation after a `let` pattern describes the entire initializer and supplies its ordinary literal context.
- A struct pattern names its struct or a matching alias. Field selection is independent of source order. Use shorthand `Row { key, .. }`, renaming `Row { key: label, .. }` or nested patterns. Cover every field or end with `..`. Reject duplicate or unknown fields and incompatible specializations. Resolve generic field types against the subject's type arguments.
- Write `mut` immediately before the name to make an individual binding mutable. Reassigning it leaves the original value and other bindings unchanged. Reject duplicate names anywhere in one pattern. Repeated `_` is permitted. Outer names can be shadowed.
- A match arm can use these bindings for its subject, in the payload of a matched variant, or on the selected side of a union type test. Check the variant or union tag before accessing any payload. Evaluate a guard with the new bindings in scope.
- `let` and `for` patterns must always succeed for the static type. A literal test or a choice of enum variants belongs in a match. This RFC covers unpacking inside a selected case. Further tests on nested fields need a coverage algorithm for combinations of cases.
- Lower unpacking to ordinary field projections, local copies and bindings. Keep package order, public layouts, closure captures and GC roots unchanged.

## Alternatives and costs

Introducing separate tuple-assignment syntax would require rules for overlapping destinations. A binding creates fresh locals and naturally respects the existing snapshot semantics. Requiring `..` for missing struct fields makes accidental omissions visible. Using `mut` on individual names makes mixed bindings possible without another declaration.

## Compatibility

Existing single-name declarations and match arms keep their meaning. The additional patterns were previously rejected. No new keyword, runtime call or host representation is needed.

## Verification

Execute the guide, dictionary loops, nested tuples and generic structs on both targets. Check side effects, closure capture, mutable projections, guard scope, discarded fields, alias resolution, package permutations and precise rejection of invalid patterns.

## Decision and evidence

Use one pattern grammar for all three binding sites. Each name controls its own mutability, and omitted fields are explicit. The [execution suite](../tests/conformance/destructuring.rs) covers the example, aliases, closure snapshots and evaluation order. The [checker tests](../tests/check.rs) cover rejection cases and the [order tests](../tests/order.rs) exercise generic fields and dictionary iteration across files.
