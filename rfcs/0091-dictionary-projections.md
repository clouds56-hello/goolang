# RFC 0091 · Type inference and traversal for dictionary projections

**Status** Proposed
**Opened** 2026-12-17
**Related work** [Dictionaries](0010-keyed-collections.md), [Uniform calls](0083-uniform-calls.md), [Lookup defaults](0088-get-default.md), [Dictionaries from keys](0090-dict-fromkeys.md)

## Problem

A function returning a list of key and value pairs has already told the compiler both types. A return expression like `dict().items()` still asks the author to repeat them. The same problem occurs with `dict::fromkeys(rooms, []).values()` when the return type tells us what each empty list contains.

A direct query such as `sales.values().sum()` currently builds a list of values before summing them. Preserve the useful list type while letting a direct consumer work from the entries.

## Guide

```rust
fn main() {
  let empty: [(str, i32)] = dict().items();
  let names: [str] = dict::fromkeys([], 0).keys();
  let trays: [[str]] = values(dict::fromkeys("ab", []));
  println(empty, names, trays);

  let sales = {"tea": 4, "jam": 3, "tea": 2, "rice": 6};
  println(keys(sales), sales.values().sum());
  println(sales.values().reversed().take(2));
}
```

```text
[] [] [[], []]
["tea", "jam", "rice"] 11
[6, 3]
```

`items()` exposes both types. `keys()` only tells us the key type. In the second line `0` supplies the value type. In the third line `"ab"` gives us two string keys and `[[str]]` supplies the type of each empty tray.

`let xs: [str] = dict().keys();` still leaves the value type unknown. Write `dict::<str, i32>().keys()` or choose an initializer such as `dict::fromkeys([], 0).keys()`.

## Rules

- Keep `d.keys()` and `keys(d)` equivalent. The same holds for `values` and `items`. Prefer a receiver method, then a lexical binding and applicable callable field under the existing [uniform call rules](0083-uniform-calls.md). Only the built-in projections use the new inference rule.
- For `dict<K, V>` the respective result types are `[K]`, `[V]` and `[(K, V)]`. Use one matching result context to fill missing component types in a dictionary expression. Retain known components. For example, a stored `dict<str, i32>` cannot supply `[int]` through `values()`. Check the key type and all initializer expressions normally.
- When both types are supplied by `items()`, `dict()` and the empty literal `{}` can use those types. Do not guess a remaining type or choose between several incompatible possible result types.
- Evaluate the receiver once, before any later arguments of a surrounding call. Use dictionary insertion order. Selecting a column of a dictionary directly in a loop, index, slice or query can read each required field from the entries. Preserve logical positions under reversal, filtering by position, pairing and sampling.
- All three calls still produce ordinary list values when stored, returned, captured or passed to a function. Replacing an entry in a mutable binding cannot change an existing list. Do not expose a new runtime view type or a mutation API.
- Both backends preserve the host formats. Wasm dictionaries already contain ordered pairs. CPython may take an ordered snapshot for indexed traversal. Materialize only the requested projection when a list is needed.

## Alternatives and costs

An explicit type argument on every empty dictionary is predictable, but duplicates information already present in the signature. Inferring every component from the projected result could also change established input types. Limit inference to missing information. A separate lazy public view type would change equality, assignment and host interfaces.

## Compatibility

Previously checked programs retain their ordinary projection types and evaluation order. Missing annotations can now be inferred in more expressions. The traversal optimization changes generated code.

## Verification

Run the guide and its explicit equivalent. Test insufficient evidence, callbacks, overloads, explicit owner types, collection literals, source order, private names, closures, default arguments and saved snapshots. Compare direct and stored projections under composition, effectful arguments, repeated keys, bounds and host GC. Check emitted operations for avoidable projected lists and compare both backends and all supported versions.

## Open questions

An operation that updates existing keys from another source would require separate ordering and type rules.

## Decision and evidence

Evaluate contextual projections against explicit owner types and direct traversal against saved lists.
