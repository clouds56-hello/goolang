# RFC 0018 · Generic type aliases

**Status** Implemented, extended by [0139](0139-type-parameter-defaults.md) and [0294](0294-type-requirements.md)
**Opened** 2026-12-16
**Related work** [Package compilation](0001-package-compilation.md), [generic data](0004-generic-data.md), [keyed collections](0010-keyed-collections.md), [matching](0016-nested-matches.md)

## Problem

`type Counts = dict<str, int>;` can name one dictionary type. A family of dictionaries indexed by name, a standard error type or a repeated tuple currently needs to spell out the whole structure at each use. Defining a wrapper struct for every abbreviation would add identity, construction and fields.

## Guide

```rust
fn main() {
  let readings: ByName<Pair<int>> = {"a": (2, 3), "b": (4, 7)};
  for (label, pair) in readings.items() {
    let (left, right) = pair;
    println(label, left + right);
  }
  let ok: Checked<int> = Checked::Ok(9);
  let missing: Maybe<int> = None;
  println(text(ok), text(Checked::Err("absent")), missing);
}

fn text(result: Checked<int>) -> str {
  match result {
    Checked::Ok(n) => str(n),
    Checked::Err(e) => e,
  }
}

type Checked<T> = Result<T, str>;
type Pair<T> = (T, T);
type ByName<V> = Index<str, V>;
type Index<K, V> = dict<K, V>;
type Maybe<T> = T | None;
```

This prints

```text
a 5
b 11
9 absent None
```

`Pair<i32, str>` supplies two arguments to a one-parameter alias. Use `Pair<i32>` for two integers or `(i32, str)` for unlike fields.

## Rules

- Declare `type Name<A, B> = Type;` at package scope. Parameters are local to the right side. Follow the same uniqueness and shadowing rules as generic data. Require every alias parameter to appear in the expanded type.
- Resolve aliases by dependency across the complete package. Diagnose cycles, unknown names, incorrect argument counts and excessively large expansions, including in unused declarations. Apply arguments simultaneously. Parameters may repeat, change order or occur under further type constructors.
- An application is the expanded type in every position, including overloads, constants, signatures, field projections, union tests and type inference. No new value representation, allocation, nominal identity or backend instruction arises.
- Inside an alias template, a parameter may stand for an ordered key or a union member. After application, flatten unions, sort the members and remove duplicates. A single member collapses to its own type. Validate key types and union members after substitution. Generic functions and data declarations can use `T | None` with one open payload. Unions with several present alternatives require concrete members. A key position may use a parameter. For example, `Index<T, str>` carries its [key requirement](0294-type-requirements.md) into the enclosing declaration.
- When an alias expands to a struct or enum, its name selects the same constructors and patterns. Apply the alias arguments to the definition's fields before inferring from supplied values. Keep fixed arguments fixed. Repeated parameters must agree. Resolve pattern fields from the subject's actual type, checking the alias against that type first.
- Inference remains structural. A union can erase information about which parameter contributed a member. If inference cannot determine a unique binding, give the concrete type an alias or use the original nominal constructor with a result annotation.

## Alternatives and costs

Nominal wrappers can enforce separate invariants but introduce a different type. Text substitution makes cycles and accidental capture harder to diagnose. Resolving a template once keeps inference independent of declaration order. Substitution can multiply a type's size, so each expansion retains the existing size and depth limits.

## Compatibility

Existing aliases take zero parameters. Existing type and expression syntax is unchanged. Applications use the same angle brackets as generic data. The runtime sees the underlying types on Wasm and CPython.

## Verification

Run the guide, nested and reordered aliases, generic constructor and pattern inference, union normalization, higher-order functions, fixed errors, ordered keys, closures and recursive nominal data. Check cycles across files, discarded parameters, duplicate or shadowed arguments, wrong shapes, invalid keys, type growth and identical artifacts across package orders.

## Decision and evidence

Keep an alias's declared arity separate from its expanded shape and substitute the underlying field types before constructor inference. The [alias checks](../tests/aliases.rs) compare binaries with and without aliases, enforce validation and diagnose cyclic or excessive expansion. The [execution tests](../tests/conformance/aliases.rs) cover the guide, captures, reordered arguments and recursive enums. The [decimal package](../examples/decimal) uses an alias across files.
