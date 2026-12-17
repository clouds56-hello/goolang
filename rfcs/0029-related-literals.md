# RFC 0029 · Inferring related data literals

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Generic data](0004-generic-data.md), [explicit type arguments](0019-explicit-type-arguments.md), [context from a union member](0028-union-context.md)

## Problem

The rows `[Option::Some(7), Option::None]` infer their type from the first element. Reversing them loses that information. With a `Result`, neither `Ok(7)` nor `Err("missing")` alone supplies both type arguments. A collection or conditional can supply the missing information locally.

## Guide

```rust
fn main() {
  let rows = [Option::None, Option::Some(7)];
  let outcomes = [Result::Ok(7), Result::Err("missing")];
  let pages = [[], [1, 2]];
  let scores = {"today": [], "yesterday": [42]};
  println(rows, outcomes);
  println(pages, scores);
  for row in rows {
    let outcome = match row {
      Option::None => Result::Err("empty"),
      Option::Some(n) => Result::Ok(n),
    };
    let message = if outcome == outcomes[0] { [] } else { ["check"] };
    println(outcome, message);
  }
}
```

This prints

```text
[Option::None, Option::Some(7)] [Result::Ok(7), Result::Err("missing")]
[[], [1, 2]] {"today": [], "yesterday": [42]}
Result::Err("empty") ["check"]
Result::Ok(7) []
```

`let rows = [[], []];` has no evidence for the element type. Give the collection a type, such as `let rows: [[int]] = [[], []];`. Likewise, use `Result::<int, str>::Ok(1)` if every entry supplies only a success value.

## Rules

- Keep explicit annotations, explicit type arguments and types already determined by an enclosing expression. When the first value lacks data type arguments, examine its peers for missing pieces. Peers include list elements, dictionary values, results of an `if` with `else`, and bodies of a `match`. Fields of one generic constructor can constrain the same type parameter.
- Compare corresponding positions in lists, tuples, keyed collections, records and enums. Keep the identity of a record or enum and resolve aliases before comparing. A missing argument can use the corresponding known type. Two concrete types must agree. There is no automatic union construction, widening of existing values or overload search.
- Look for type information in literals, names with known types, data constructors and calls with a known result. Account for bindings introduced by conditional patterns and match arms. A block may supply evidence through its tail expression. After intervening statements, ignore evidence that would require assuming a local still refers to an outer binding. A direct return or loop exit supplies no result to the group. Unknown information never escapes as a type. Use only a complete, valid type as a hint. Other expressions retain ordinary contextual checking.
- The extra analysis is local and read-only. A group has a budget of 65,536 steps for traversing expressions, fields and types. Stop as soon as all missing pieces are available. If there is insufficient or contradictory evidence, retain the ordinary checker and its diagnostics. A programmer can always supply an annotation.
- Type check and lower every source expression normally with its resulting context. Evaluate each element or field once in source order. Run only the selected branch and preserve guard effects, short-circuiting, closure captures and tail position. There are no new runtime operations.

## Alternatives and costs

Explicit annotations are precise, though they repeat type arguments and make a collection's usability depend on the first element. A full inference engine could infer through arbitrary functions and operators, with much broader implications for overload ranking and diagnostics. Limited structural inference solves the missing-data cases without evaluating code or backtracking through calls.

## Compatibility

Fully typed inputs retain their established behavior. The change accepts additional expressions that previously lacked type arguments. The same checker feeds both emitters. The package stays the compilation unit and all referenced declarations are available regardless of file order.

## Verification

Run the guide, swap the order of variants, test empty and nested containers, generic functions and aliases, shadowing, effects and branch selection. Reject ambiguous, inconsistent and invalid data. Exercise wide collections, type-size limits, package permutations and all supported runtimes.

## Decision and evidence

Use complete hints from bounded structural inference. Keep ordinary checking responsible for coercion, diagnostics and code generation. The [execution tests](../tests/conformance/inference.rs) exercise the guide, generic results, aliases, repeated fields, names that shadow other bindings, branch effects, nested literals and calls. The [negative tests](../tests/check.rs) cover unresolved types, disagreement, explicit arguments, the analysis budget and expanded type size. The [artifact comparison](../tests/order.rs) checks that inferred and explicitly annotated programs produce identical application and test binaries in every format. The [roster](../examples/roster.goo) starts its groups with an empty list.
