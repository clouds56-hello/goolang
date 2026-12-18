# RFC 0050 · Destructuring lambda parameters

**Status** Implemented, extended by [0138](0138-exhaustive-bindings.md)
**Opened** 2026-12-17
**Related work** [Destructuring bindings](0015-destructuring.md), [traversal rows](0030-enumerate-zip.md), [list patterns](0038-list-patterns.md), [callback type context](0046-callback-context.md), [generic results](0049-result-context.md)

## Problem

A callback over `items.enumerate()` receives a pair. In a loop we can name the parts as soon as we receive the pair. In a callback we have to repeat field accesses or introduce a block and a `let` before computing the result. Naming fields in the parameter list works especially well when the row contains other records.

## Guide

```rust
struct Line { name: str, count: i32 }

fn main() {
  let lines = [
    Line { name: "pear", count: 2 },
    Line { name: "fig", count: 3 },
  ];
  let labels = lines.enumerate(1).map(((n, Line { name, .. })) => f"{n}. {name}");
  let total = lines.fold(0, (sum, Line { count, .. }) => sum + count);
  let repeat = ((text, times): (str, i32)) => text * times;
  println(labels, total);
  println(repeat(("go", 2)));
}
```

The program prints

```text
["1. pear", "2. fig"] 5
gogo
```

In `((n, row)) => ...` the outer parentheses delimit the parameter list. The inner parentheses unpack one tuple. In `(sum, row) => ...` there are two parameters. The call `pairs.map((a, b) => a + b)` therefore supplies a function with the wrong arity. For pairs of numbers write `pairs.map(((a, b)) => a + b)`.

## Rules

- In a parenthesized lambda parameter list, allow an unconditional pattern and an optional type after each parameter. Keep `x => ...` as the short form for one name. An annotation describes the whole argument, as in `((x, y): (i32, int)) => ...`.
- Determine each parameter's type from the function context or an annotation. An annotation must agree with any known type. The existing callback rules apply to generic calls, empty inputs, branch results, partial signatures, reducers and default arguments. Patterns by themselves never supply a missing input type.
- Use the unconditional binding rules for tuples, records, `_`, unit and list patterns such as `[..values]`. Field renames and nested patterns have their ordinary meaning. Literal tests, enum cases, alternatives, union tests and required list positions can fail. Use a `match` or conditional binding in the body for those.
- Each bound name must be unique across the parameter list. `_` discards a position and may repeat. Names shadow surrounding bindings for the full body and nested closures capture the unpacked values. The parameters are immutable. Create a local with `let mut` to change a value.
- Evaluate each argument once. Reserve one argument position per parameter, including discarded ones. Then project the bound fields before evaluating the body. A destructuring parameter has the same function type, evaluation order and representation as a named parameter followed by a matching `let`. All parameters are available when the body begins.
- Local bindings never escape their callback through type preview. Preserve all existing checks on callback arity, result types, early returns, captures and assignment.

## Alternatives and costs

Letting a two-parameter lambda also consume one pair makes arity depend on the call site. The extra parentheses keep both forms unambiguous even in a stored function value. Keeping all destructuring inside the body is already possible and can be useful for a second binding or a fallible match.

## Compatibility

Existing one-name and multi-parameter lambdas keep their meanings. This change is confined to lambda inputs. Declared function parameters retain their current syntax. The compiler's Rust syntax tree stores a pattern in each lambda parameter position. Wasm and CPython keep the existing function and closure layouts.

## Verification

Run the guide, compare shorthand with a `let` in the callback body and test nested tuple and record bindings. Exercise folds with several arguments, empty collections, generic callers, named arguments, aliases, shadowing, effects, captures and early returns. Reject inconsistent types, duplicate names and refutable patterns. Check collection of captured values and deterministic artifacts across shuffled files and imports.

## Decision and evidence

Keep tuple inputs distinct from multi-argument functions. Validate all bound names before type inference, then use ordinary local projections with each input in its original parameter slot. This also catches duplicate names in an otherwise untyped lambda. The callback preview can follow fields through `enumerate`, `zip` and dictionary entries.

The [execution suite](../tests/conformance/lambda_patterns.rs) covers the example, unit and single-field tuples, list rests, generic calls, early returns, partial annotations and callbacks with up to 1,050 parameters. The [diagnostics](../tests/lambda_patterns.rs) check exact error ranges and both locations of a duplicate binding. The [package tests](../tests/order.rs) compare ordinary bindings with parameter patterns in application and test binaries. The [host fixture](../tests/fixtures/callbacks.goo) keeps 12,000 projected lists alive after collection on [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs). See the [leaderboard](../examples/leaderboard.goo) for a sorting key that names only the score.
