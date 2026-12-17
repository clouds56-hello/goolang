# RFC 0092 · Set relationships with iterable inputs

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Dictionaries and sets](0010-keyed-collections.md), [Direct queries](0036-direct-queries.md), [Uniform calls](0083-uniform-calls.md), [Value search](0085-value-search.md), [Dictionary projections](0091-dictionary-projections.md)

## Problem

A program has a set of required features and a list of features enabled by a configuration file. The list can repeat a feature. To check coverage today the author can convert it to a set and use `<=`. That conversion can cost far more than the test itself, especially when checking a small set against a range with millions of elements.

## Guide

```rust
fn main() {
  let required = {"sign-in", "email"};
  let enabled = ["search", "email", "email", "sign-in"];
  let blocked = frozenset(["export", "billing"]);
  println(required.issubset(enabled));
  println(isdisjoint(blocked, enabled));

  let seats = set([1, 3, 5]);
  println(seats.issuperset([5, 1, 1]), seats.issuperset([3, 9]));
  println(seats.isdisjoint(range(0, 2147483647, 2)));
}
```

```text
true
true
true false
true
```

`required.issubset(enabled)` checks that both required features are enabled. The extra occurrence of `"email"` makes no difference. `isdisjoint(blocked, enabled)` checks that none of the blocked features are enabled. A set of odd seat numbers has no members in common with the range of even numbers.

`seats.issubset(["1", "3"])` fails because the elements have type `str`. Use `seats.issubset([1, 3, 5])` for integer seats. Use `set([1, 3]).issubset(seats)` when the receiver starts as a list.

## Rules

- Accept `s.isdisjoint(xs)`, `s.issubset(xs)` and `s.issuperset(xs)`. The same functions work as `isdisjoint(s, xs)`, `issubset(s, xs)` and `issuperset(s, xs)`. Use the existing [order of lookup](0083-uniform-calls.md). A selected receiver method or lexical binding keeps its own arity and signature. The built-ins take two positional arguments including the receiver.
- The receiver is a `set<T>` or `frozenset<T>`. The second expression can be any iterable of the same element type. A dictionary contributes its keys, text contributes Unicode scalars as strings and binary data contributes `i32` bytes. A projected list contributes its selected elements. Keep the existing scalar key restrictions. Reject a mismatched element type even when one input is empty.
- Give literal elements their usual context. For example, `set::<int>().issuperset([1])` checks `1` as an `int`. A known iterable element can type the empty set in `set().issubset(["a"])`. If neither expression supplies the type, add an annotation or an explicit type argument. Do not change an already stored element type.
- Return a `bool`. `isdisjoint` is true exactly when there is no common member. `issubset` is true when every receiver member occurs in the second input. `issuperset` is true when every element of the second input occurs in the receiver. Duplicates do not affect any answer. Two empty sets satisfy all three tests.
- Evaluate both expressions once in written order before the membership test. An effect in the second expression cannot change the first value. A return or failure in the first expression prevents evaluating the second. Materialized lists and comprehensions still evaluate all their elements.
- Use the same key checks as ordinary set membership. `isdisjoint` can stop at the first common member and `issuperset` at the first missing member. For an ordinary sequence check elements in traversal order until that decision. A visited NaN fails. `issubset` has the key validation of converting the iterable to a set, including rejecting any NaN.
- A dictionary or set already supports membership. A range and its direct slices, samples and reversals contain distinct values at predictable positions. Keep these tests independent of the size of a large range when the receiver is small. Avoid constructing a result collection. Preserve both targets' host formats.

## Alternatives and costs

The existing comparisons are concise when both operands are sets. Keep their type rules so an accidental comparison between a list and a set still fails. A hand-written `all` or `any` can stop early but makes the reader determine which operand supplies elements and which supplies membership. The named tests also let the compiler select direct lookups for ranges and dictionaries. Checking subset against an arbitrary sequence may require temporary storage for the distinct keys.

## Compatibility

The three functions extend the prelude. Existing declarations, imports, local callables, receiver methods and callable fields retain their meaning. No change to comparison operators, object layout or the calling convention is needed.

## Verification

Run the guide and rejected calls. Cover empty and repeated inputs, different scalar types, dictionary projections, text and binary sources, short-circuiting, NaN, captures, control flow and mutations during argument evaluation. Check both call forms against receiver methods, sibling declarations, imports and lexical shadows. Compare direct range tests with a small enumerated model and exercise large endpoints on all five hosts. Check debug, release and fresh builds.

## Open questions

Named operations that return the union, intersection or difference of several iterables would need their own result-type and argument rules.

## Decision and evidence

The [checker](../src/check/calls/set_relations.rs) checks methods and lexical bindings before applying a set signature. A set receiver with an unknown element type can learn it from the second expression. Delaying the second expression's instructions preserves the receiver's effects. A dictionary with an overloaded initializer can accept a key hint independently of its value type.

Use ordinary comparisons for two sets. A dictionary and a range already support direct membership. Their sizes can rule out containment, and disjointness only needs to visit the smaller side. A list can have duplicates, so its raw length cannot disprove containment. The [conformance tests](../tests/conformance/set_relations.rs) include repeated elements, failing probes and both directions of type inference. The [package tests](../tests/cli/modules.rs) and [artifact comparisons](../tests/order.rs) exercise imports and methods of the same name.

[Wasm](../tests/wasm.rs) and [Python](../tests/python.rs) exercise [compact ranges and captured sets](../tests/fixtures/set_relations.goo) across host collection. The [rehearsal example](../examples/rehearsal.goo) checks available hours, equipment and conflicts.
