# RFC 0024 · Structural equality

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Generic data](0004-generic-data.md), [unions](0007-union-dispatch.md), [scalar equality](0009-python-primitives.md), [keyed collections](0010-keyed-collections.md) and [comprehensions](0023-comprehensions.md).

## Problem

A test for a function returning `[Point]` currently needs a length check followed by separate field checks. Comparing the entire result is clearer and also lets list membership work with tuples, records and variants.

## Guide

```rust
struct Point { x: i32, y: i32 }

enum Path {
  End,
  Step(Point, Path),
}

fn main() {
  let points = [Point { x: i, y: i + 1 } for i in 0..2];
  let start = Point { y: 1, x: 0 };
  println(start in points, points == [start, Point { x: 1, y: 2 }]);
  let path = Path::Step(start, Path::End);
  println(path == Path::Step(points[0], Path::End), path != Path::End);
  let maybe: Option<(i32, str)> = Option::Some((3, "east"));
  println(maybe == Option::Some((3, "east")), maybe == Option::None);
}
```

```text
true true
true true
true false
```

Two records called `Point` and `Size` are different types even if their fields have matching types and names. Compare their fields explicitly or convert them to the same type first.

## Rules

Evaluate the operands of `==` and `!=` once in source order. The result is `bool`. Inequality negates equality. No identity check can replace comparison of the components. For example, a list containing a NaN compares unequal to itself.

- Unit compares equal to unit. Existing numeric, boolean, string, buffer, range, dictionary, set and singleton rules continue to apply.
- Lists with the same element type compare lengths, then corresponding values in index order. Tuples with the same type compare in field order.
- Records require the same nominal type and type arguments after alias expansion. Compare fields in declaration order, regardless of the order used to construct each record.
- Enums, including `Result`, require the same instantiated type. Compare tags first. Equal tags compare only the active payload, in declaration order. Empty variants with equal tags are equal.
- Unions, including `Option<T>`, compare their member tags before comparing their payloads. A member or a narrower union can be injected into a matching wider union. Values with different tags are unequal even if a direct numeric comparison would promote them.
- Stop at the first mismatch. List membership and dictionary value comparisons use the same equality operations. A dictionary's iteration order remains irrelevant to equality. Structural comparison does not expand the set of legal dictionary keys.
- When one side supplies a concrete aggregate type, the other side can use it for a literal or constructor, including `[]` and `Option::None`. Two underspecified operands still need an annotation. Independent values of different aggregate types do not gain implicit conversions.
- All reachable component types must support equality, even for empty lists and inactive variants. Function values and unconstrained type parameters lack equality. Users can supply an explicit comparison function for generic data. No ordering operators are added.

A recursive declaration may refer back to a comparison for the same type. Reserve the helper before checking its fields and share it across occurrences. Bound the expansion of changing generic arguments with the compiler's type size checks. Cyclic host objects are outside the existing value representation. Runtime recursion follows the normal call and tail-call rules.

## Alternatives and costs

Using native container comparisons would tie equality to backend representation and object identity. Type-directed helpers give both targets the same traversal order, short-circuiting and numeric semantics. They add a call for a composite comparison and generate code for distinct instantiated types. Comparing a shared subvalue at two positions may visit it twice.

## Compatibility

This adds comparisons to previously rejected programs. Existing scalar and keyed-collection comparisons retain their rules. Aliases remain transparent. No new keywords, host layouts or imports are required.

## Verification

Compare empty and singleton values, aliases, enums and records, unions, cyclic declarations, containers of records and lists of shared floating-point values. Check evaluation order, early mismatches, list membership, recursive inputs, inaccessible fields, function types, generic expansion and reordered packages. Run the guide on both targets and compare independent builds.

## Open questions

Ordering, user-defined equality and generic constraints are separate design questions.

## Decision and evidence

Implemented using [typed comparisons](../src/check/equality.rs) and [shared private functions](../src/check/generated.rs). The prototype exposed a stack limit when alternating types required different argument signatures. The [tail-call pass](../src/link/tail.rs) combines eligible calls with the same result type, keeping exact signatures on each wrapper. A private loop can handle different argument counts within the linker's expansion limit. [Execution tests](../tests/conformance/equality.rs) cover 50,000 links, 20,000 alternating nodes, early mismatches and scalar edge cases. [Checker tests](../tests/check.rs) verify helper sharing, diagnostics and bounded expansion. The [roster tests](../examples/roster.goo) compare complete lists.
