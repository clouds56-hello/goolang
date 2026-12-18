# RFC 0121 · Tuple rest patterns

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Destructuring](0015-destructuring.md), [Nested matches](0016-nested-matches.md), [List patterns](0038-list-patterns.md), [Lambda patterns](0050-lambda-patterns.md), [Integer range patterns](0073-integer-range-patterns.md), [Tuple repetition](0120-tuple-repetition.md)

## Problem

A journey stores its start, intermediate stops, destination and duration in one tuple. A routing function needs the stops together. A display can read just the duration. Spelling out every projection ties both functions to a particular number of stops. A list slice requires every field of the original tuple to have the same type.

## Guide

```rust
fn main() {
  let journey = ("York", "Leeds", "Preston", "Lancaster", 143);
  let (start, ..stops, finish, _) = journey;
  println(start, "to", finish, "via", ", ".join(stops));
  let (.., minutes) = journey;
  println(minutes, "minutes");
}
```

```text
York to Lancaster via Leeds, Preston
143 minutes
```

A bare `..` skips the remaining fields. Give it a name to keep them. Here `stops` is `("Leeds", "Preston")`, with type `(str, str)`. A rest can appear anywhere in the tuple. In `let (first, ..tail) = (1, "tea", true);`, `tail` has type `(str, bool)`.

A rest can cover zero fields. In `let (first, ..middle, last) = (1, 2);`, `middle` is unit. With one field the result is a one-field tuple. After `let (first, ..tail) = (1, 2);` write `tail.0` to read `2`. If you only need the number itself, write `let (_, last) = (1, 2);`.

A pattern such as `(first, ..a, ..b, last)` is ambiguous. Bind one middle and destructure it in a second statement if necessary.

## Rules

- In a tuple pattern accept one `..`, `..name` or `..mut name` at any field boundary, including the beginning and the end. Allow a trailing comma. `.._` discards the middle like `..`. Use `..mut tail` for a mutable binding, with the existing restrictions on lambda parameters. Annotate the whole tuple to provide a type for the initializer.
- An ordinary parenthesized pattern remains a grouping without a comma. A rest alone identifies the tuple pattern, so `(..row)` and `(..row,)` bind the entire tuple. Accept unit as the tuple of zero fields in patterns. A tuple rest applied to a scalar or a list is a type error.
- Preserve existing integer range patterns. The first field in `(..4, ..tail)` tests integers below four, the second binds the rest. `(..4)` remains a grouped integer range. A list still reserves an initial `..` for its rest and accepts a grouped range such as `[(..4), ..tail]`.
- Let a tuple have `n` fields and a pattern have `p` prefix and `s` suffix fields. Require `p + s <= n`. Check each prefix field starting at zero and each suffix field starting at `n - s`. A named rest receives the fields from `p` up to but excluding `n - s`, in order, retaining each field type. An exact pattern without a rest continues to require the full number of fields.
- Use the same rule in a binding, a lambda parameter, a loop, a comprehension, an alternative or a conditional pattern. Names have the ordinary lexical scope. Check duplicates, mutability and alternative bindings as for explicit fields. A rest can bind one name. Apply a subpattern by destructuring that name separately.
- Tuple widths are static. A rest requires no runtime test. Prefix and suffix patterns retain their existing conditions. Treat skipped fields as wildcards for exhaustiveness and unreachable-arm checks. A rest with irrefutable surrounding fields is itself irrefutable.
- Evaluate the subject once. A discarded rest requires no projections. A whole rest reuses the input. An empty rest yields unit. A partial nonempty binding copies the selected fields into a tuple, sharing referenced objects and keeping snapshots alive. When matching a direct row from `zip` or `enumerate`, pack the selected fields directly. Keep ordinary order and conditional evaluation of guards and alternative bindings.

## Alternatives and costs

An underscore for each unwanted field works for a known layout, but every change to the width requires updating each pattern. Capturing a list would give up the individual types of mixed fields. Reusing the list spelling and keeping a tuple result fits the existing static distinction between tuples and lists. A named middle costs one word or reference per selected field. Use `..` when only the ends are needed.

## Compatibility

Existing tuple, list, range and grouped patterns keep their meaning. The syntax introduces no keywords or changes to calls or public value layouts. Rust visitors that match the public syntax exhaustively must handle `PatternKind::TupleRest(Box<SequencePattern>)`. Exact tuples retain `PatternKind::Tuple(Vec<Pattern>)`. The name `ListPattern` remains available for the shared structure. A new IR operation `Op::TupleFields { source, start, width }` uses zero-based field positions. CPython takes a native tuple slice. Wasm copies a contiguous region into one traced block.

## Verification

Run the guide and a stopover example. Test every binding context, named and discarded rests, unit, singleton, tuple aliases, nested lists, typed and mutable bindings, guards, ranges and alternatives. Reject repeated rests, duplicate names, mismatched shapes, refutable parameters and inconsistent alternative bindings. Compare skipped fields to explicit wildcards and enumerate coverage for boolean tuples. Check the largest supported tuple, direct rows, object identity, lifetime after host release, earlier patterns and package permutations on both targets.

## Open questions

Argument unpacking and variadic functions require separate call and overload rules. This proposal covers patterns only.

## Decision and evidence

Adopt a single optional rest with a statically typed tuple result. The [parser](../src/parser.rs) distinguishes a rest from a range by the token following `..`. The [checker](../src/check/patterns.rs) turns each suffix test into an ordinary field projection. The [execution suite](../tests/conformance/tuple_rest.rs) covers the guide, nested bindings, closures, guards and alternatives. The [stopover example](../examples/stopovers.goo) uses both named and discarded rests.

In a prototype comparison, 6,600 generated boolean matches had the same coverage as the corresponding patterns with explicit wildcards. Complete matches produced 7,956 identical binaries. Across 14,256 previous pattern programs, all 6,895 successful builds and all 7,361 diagnostics stayed the same. On each of five hosts, 32,000 inputs across 317 field selections exercised the [shared fixture](../tests/fixtures/tuple_rest.goo), including retained lists, arrays, views and functions.
