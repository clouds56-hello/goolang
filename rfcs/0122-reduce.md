# RFC 0122 · Reduction from the first item

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Direct queries](0036-direct-queries.md), [Typed reductions](0037-typed-reductions.md), [Callback context](0046-callback-context.md), [Uniform calls](0083-uniform-calls.md), [Named callbacks](0105-named-callbacks.md), [Prelude callbacks](0111-prelude-callbacks.md)

## Problem

A scheduler receives a set of available days from each person. Taking the intersection of all the replies gives the days everyone can attend. Starting `fold` with an empty set would erase every day. Starting with all possible days requires the scheduler to know them in advance. With no replies, the scheduler needs to distinguish missing information from a real scheduling conflict.

## Guide

```rust
fn main() {
  let shifts = [{"Mon", "Wed"}, {"Tue", "Wed"}];
  let shared = shifts.reduce((left, right) => left & right);
  println(shared);
  let missing: Option<set<str>> = [].reduce((a, b) => a & b);
  println(missing);
  println(reduce([20, 4, 3], (a, b) => a - b));
}
```

```text
Option::Some({"Wed",})
Option::None
Option::Some(13)
```

The first reply supplies the initial set. With one reply its entire set survives. With two disjoint replies the intersection is `Option::Some(set())`. Only a missing first reply gives `Option::None`. The last line computes `(20 - 4) - 3`.

A step like `names.reduce((total, name) => total + name.len())` would start with a string where it needs a number. To count characters, write `names.fold(0, (total, name) => total + name.len())`. With `fold` the starting value fixes the accumulator type, which can differ from the item type.

## Rules

- Add a two-argument prelude function. Accept `reduce(xs, combine)` and `xs.reduce(combine)`. Use ordinary receiver priority, lexical scope and imports. A method named `reduce` on a user type has priority in both forms. A qualified path selects its own declaration. An unrelated module cannot supply a callback implicitly.
- For an iterable of `T`, check `combine` as `(T, T) => T`. The result is `Option<T>`. Use the normal callback rules for lambdas, saved functions, overloads, generic functions and prelude references such as `max`. A typed function value can refer to `reduce` itself.
- A known result of `Option<T>` can give an empty input its item type. Otherwise either parameter of a callback with a known signature can supply it. A source with an established type keeps that type. Reject a mismatched parameter or result even if there will be no calls. When `[].reduce(max)` lacks enough information, supply a result annotation or a typed list.
- Evaluate the input and the callback expression once in source order, including for an empty input. Read the original input snapshot. Visit rows in the same order as `for`. This includes dictionary keys, sorted set members, Unicode scalars, binary octets, matching tuple fields and direct projections such as `zip`.
- Use the first item unchanged. For each later item, set the accumulator to `combine(accumulator, item)`. Preserve the order of effects, rounding and failures. A callback failure stops execution at that invocation. No seed, truth conversion or early exit is implicit.
- Return `Option::None` for zero rows. Otherwise return `Option::Some(accumulator)`. Keep an option-valued item intact, including `Option::Some(Option::None)`. Keep the accumulator and callback live across iterations. Both targets can construct the outer option once after the loop.

## Alternatives and costs

A required seed makes the empty result explicit and can give the accumulator its own type. Keep `fold` for that case. Taking the first item and folding the rest by hand can require a saved collection or a second traversal. Failing on empty input would force callers to guard the same traversal. An option costs one wrapper per result and lets callers handle empty input with matching, `?` or `unwrap_or`.

## Compatibility

This adds a prelude name and keeps the existing grammar and host types. Existing declarations, local bindings, imports, methods and callable fields named `reduce` keep their usual priority. To call a function in a sibling module, qualify it or bring it into scope with `use`. Previously unresolved names may now select the prelude or report an argument error.

## Verification

Run the guide and the scheduler example on both targets. Check noncommutative steps, empty inputs, singletons, nested options, false values, typed callbacks, failure order, aliases, overloaded functions and method priority. Compare saved and direct traversals, including a range larger than a materialized list. Test collection while a closure and a memory view remain reachable through the result. Compare binaries and diagnostic spans after changing file and declaration order.

## Open questions

An early-exit reduction would need a separate rule for a missing first item and a step returning `None` or `Err`. Use `try_fold` with a seed today.

## Decision and evidence

Adopt `reduce` with a single final option. It distinguishes no inputs from an empty or missing item and works with the ordinary [traversal loop](../src/check/calls/queries.rs). The [scheduler](../examples/meeting_times.goo) covers both kinds of absence.

The prototype initially checked a typed step in isolation but lost its parameter type in `[Option::None, [].reduce(add)]`. The [shared preview](../src/check/related/callbacks.rs) now uses either callback parameter while checking related expressions. The [execution tests](../tests/conformance/reduce.rs) cover this case, effects and failure order. In 38,400 generated calls, all 1,426 previously accepted programs kept identical binaries. On five hosts, 32,000 inputs per host checked computed rows, order and [retained references](../tests/fixtures/reduce.goo). A separate run reduced 4,194,311 direct items without allocating an intermediate list.
