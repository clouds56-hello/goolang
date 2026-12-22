# RFC 0127 · Tuple truth

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Python primitives](0009-python-primitives.md), [Direct queries](0036-direct-queries.md), [Typed reductions](0037-typed-reductions.md), [Uniform calls](0083-uniform-calls.md), [Prelude callbacks](0111-prelude-callbacks.md), [Tuples as sequences](0114-tuple-sequences.md), [Adjacent pairs](0126-pairwise.md)

## Problem

A program can use `bool(rows)` to test whether a list has any entries. If each entry is a pair, `rows.map(bool)` and `rows.any()` currently fail. This exception also affects `items`, `enumerate`, `pairwise` and `zip`. A tuple has a known length, so it can use the same emptiness rule as other sequences.

## Guide

```rust
fn main() {
  let pair = (0, 0);
  let rows = [pair];
  println(bool(pair), pair.any(), pair.all());
  println(rows.any(), rows.all(), rows.map(bool));
  println(rows.any(((x, y)) => x > 0 || y > 0));
  println(range(1).pairwise().any(), range(3).pairwise().bool());
}
```

```text
true false false
true true [true]
false
false true
```

The first line asks three different questions. Is the tuple nonempty? Does it contain a nonzero field? Are all its fields nonzero? The second line tests one row. Even a row containing two zeroes has two fields. The third line shows how to test the contents of each pair.

`if pair { println(pair); }` remains a type error. Write `if pair.any() { ... }` to look for a nonzero field. For optional data use an `Option` and match its variants.

## Rules

- Once its argument has been evaluated, the built-in `bool(t)` yields `true` for any tuple `t`, including a singleton, a mixed tuple and a tuple containing a function. A field needs no truth conversion. Empty parentheses `()` denote `None`, which converts to `false` under [RFC 0298](0298-nullable-values.md).
- A condition, guard, boolean operator or predicate result still requires `bool`. Keep the ordinary rules for type evidence. For example, `bool(([],))` still needs an element type for the empty list.
- Apply [RFC 0037](0037-typed-reductions.md) to the element type. When a tuple is itself the input to `any` or `all`, its fields must have a common type. When the element type is a tuple, `any` without a predicate asks if there is a row. In this case `all` returns `true` even for zero rows. An empty `zip()` has `None` as its element type. Both `bool(zip())` and `zip().any()` yield `false`.
- A typed reference to `bool` accepts the same tuple types. A shadowing local, callable field or receiver method keeps its usual priority. The one-argument reductions always use the built-in conversion. To use a local `bool` binding as a predicate, pass it explicitly.
- Evaluate the complete argument once in order. An exit or failure in a tuple field, a traversal argument or a bound must still take effect. An explicit predicate runs in traversal order until the answer is known, including when the result type alone would allow a prediction. A function that constructs the rows still runs.
- Direct traversal plans carry their length. The built-in conversion can test that length without collecting a list. For tuple items the predicate-free queries can also use the length or a constant once input preparation is complete. This works on both backends without inspecting or allocating individual rows. Binding the result to a list or calling `list` explicitly still evaluates the list. Operations with their own size checks, such as `extend` and `scan`, keep them.

## Alternatives and costs

Requiring a predicate can catch an accidental `rows.all()` when the author meant `rows.all(((a, b)) => a < b)`. The latter remains the clearest spelling for a field test. Using the Python sequence rule keeps `any(rows)` aligned with `any(rows, bool)` and also works on mixed tuples where a field-by-field conversion would be ambiguous.

## Compatibility

This supersedes only the tuple truth exception in [RFC 0037](0037-typed-reductions.md) and [RFC 0114](0114-tuple-sequences.md). Existing explicit predicates, field projections, unit and unrelated element types retain their meaning. No source migration or ABI change is required. Testing a direct traversal may now succeed where materializing a large temporary list would have failed. A program that needs the list itself can still bind it first.

## Verification

Compare both call forms, typed callbacks, local bindings and receiver methods. Check effects, early exits, empty and unit inputs, mixed fields and invalid conditions. Exercise saved and direct rows, compact ranges and the collection of closures held by filtered tuples. Compare package order, diagnostics, output and generated instructions across the Python and Wasm targets.

## Open questions

Truth conversions for records and enums remain outside this proposal.

## Decision and evidence

Apply the sequence emptiness rule to an explicitly converted tuple. The result of a procedure is the singleton `None`. The [execution tests](../tests/conformance/tuple_truth.rs) distinguish item and field tests, effects, errors and lexical predicates. The [checker tests](../tests/check.rs) compare direct and saved results. The [host fixture](../tests/fixtures/tuple_truth.goo) verifies closures kept alive by tuple filters.

The prototype preserved all 11,923 successful programs in a 76,544-case comparison and accepted 1,546 more. Direct traversal checks changed 216 sets of emitted binaries. All 216 program bodies produced the same output on both targets before and after the change. The guide and a 32,000-input comparison passed on all five hosts.
