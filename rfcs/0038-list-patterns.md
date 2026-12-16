# RFC 0038 · List patterns

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Destructuring](0015-destructuring.md), [nested matches](0016-nested-matches.md), [conditional bindings](0017-conditional-bindings.md), [let else](0026-let-else.md), [alternatives](0027-pattern-alternatives.md)

## Problem

Reading the first and last elements of a list currently requires separate length checks, arithmetic and indexing. A programmer should be able to state the required shape alongside the element patterns and have the compiler check that shorter lists are handled.

## Guide

```rust
fn describe(xs: [i32]) -> str {
  match xs {
    [] => "empty",
    [only] => f"one {only}",
    [first, ..middle, last] => f"{first} to {last} with {middle.len()} between",
  }
}

fn head<T>(items: [T]) -> Option<T> {
  let [first, ..] = items else { return Option::None; };
  Option::Some(first)
}

fn main() {
  for xs in [[], [4], [1, 3], [1, 2, 3, 4]] {
    println(describe(xs));
  }
  let words = ["go", "goo", "gone"];
  if let [..prefix, "gone"] = words {
    println(prefix, head(prefix));
  }
}
```

This prints

```text
empty
one 4
1 to 3 with 0 between
1 to 4 with 2 between
["go", "goo"] Option::Some("go")
```

`let [x] = xs;` can fail when the list length differs from one. Use `if let [x] = xs { println(x); }` or add an `else` block that always exits.

## Rules

- A list pattern matches a value of type `[T]`, including a list type alias. `[]` accepts just the empty list. `[p, q]` requires exactly two elements, tested against `p` and `q`. Use a trailing comma if desired. Single-element lists need no comma.
- Include at most one `..`. It matches zero or more items between the prefix and suffix. For example `[x, .., y]` requires at least two items, `[x, ..]` at least one, and `[..]` matches every list. Prefix and suffix elements of a single pattern never overlap.
- `..name` captures the remaining contiguous list. `..mut name` makes that local mutable. `..` and `.._` discard the rest. A rest accepts only a name. Destructure individual elements using any existing pattern, including a nested list or an alternative. Existing duplicate name, mutability and alternative rules apply.
- Read the input once. Check the length before accessing any items. A failed size check never reads a missing element. On success bind values before the guard or body. The rest is a list with the same element type and snapshot behavior. Discarding it requires no copy. As with slices, repeatedly binding successively shorter rests can require quadratic copying.
- Use refutable patterns in `match`, `if let`, `while let` or `let ... else`. Only an all-rest list pattern such as `[..xs]` is unconditional and can also appear in an ordinary `let`, loop or comprehension. A pattern that always succeeds is redundant in a conditional binding.
- Coverage must consider lengths as well as contents. Prefix and suffix positions in different patterns can refer to the same item on short lists. In a match on `[bool]`, `[true, ..]` and `[.., false]` together cover every singleton. They miss `[]` and `[false, true]`. As elsewhere, guards can fail and the same compiler work limits apply.
- Strings, binary buffers, ranges, dictionaries and sets have distinct types. To match their iteration order as a list, use `list(input)`. Tuples retain their parenthesized patterns.

## Alternatives and costs

Only allowing a final rest would simplify coverage but require a separate idiom for the last element. Subscripts and manual slicing duplicate length checks and make missing short inputs harder to see. A rest binding follows the existing `..` used to omit struct fields. Brackets keep list shapes distinct from fixed-size tuples.

## Compatibility

Brackets in pattern position were previously rejected. No new keywords, host layouts, ownership rules or public collection types are required.

## Verification

Run the guide and check nested lists, alternatives, mutable bindings, closures, guards, partial and exact lengths, generic element types, typed union members, imports and declaration permutations. Compare coverage with independently enumerated boolean lists. Test large patterns and the analysis limit, failure before any item read and the lifetime of rest values on Wasm and Python.

## Decision and evidence

Use a single rest with any number of prefix and suffix elements. Checking the length first makes item reads safe. Matching at representative lengths handles overlap between positions from different arms. The [coverage tests](../tests/list_patterns.rs) compare 3,072 combinations with an independent matcher, check missing cases, exercise the work limit and count slice instructions. The [execution tests](../tests/conformance/list_patterns.rs) cover guards, alternatives, early exits, closures and generic payloads. The [Wasm](../tests/wasm.rs) and [Python](../tests/python.rs) host tests retain rest values across collection. Direct matches against `zip`, `enumerate` and `reversed` use the same row access as [direct queries](0036-direct-queries.md). Both hosts check the ends of a traversal with 2,147,483,647 rows. A named rest collects only the selected interval. The [route example](../examples/routes.goo) matches text after splitting it into a list.
