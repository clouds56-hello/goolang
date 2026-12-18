# RFC 0138 · Exhaustive binding patterns

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Destructuring](0015-destructuring.md), [Nested patterns](0016-nested-matches.md), [Alternatives](0027-pattern-alternatives.md), [Lambda parameters](0050-lambda-patterns.md), [Integer ranges](0073-integer-range-patterns.md), [Declared parameters](0132-parameter-patterns.md)

## Problem

For an enum with one variant, `let StopId::Code(name) = id;` currently reports that the pattern can fail. Using `if let` reports that it always succeeds and suggests an ordinary `let`. The second diagnostic is correct. The same disagreement arises when several alternatives together cover every possible input.

## Guide

```rust
enum StopId { Code(str) }
enum Arrival { OnTime(StopId), Delayed(i32, StopId) }

fn destination(Arrival::OnTime(id) | Arrival::Delayed(_, id): Arrival) -> str {
  let StopId::Code(name) = id;
  name
}

fn main() {
  let a = Arrival::OnTime(StopId::Code("Hill"));
  let b = Arrival::Delayed(5, StopId::Code("Quay"));
  println(destination(a), destination(b));
}
```

```text
Hill Quay
```

Both kinds of arrival have a destination. The parameter names that destination `id` whether it occurs in the first field or the second. There is only one way to construct a `StopId`, so an ordinary `let` can extract the name.

Writing `let Arrival::OnTime(id) = a;` still fails. A value of type `Arrival` might be delayed, even if the initializer happens to construct an on-time arrival. Bind both variants with `let Arrival::OnTime(id) | Arrival::Delayed(_, id) = a;` or use `if let` to handle just one.

## Rules

- An ordinary binding must match every value of its static input type. Use the same coverage analysis as a single unguarded `match` arm. Apply it to `let`, `for`, comprehension inputs, declared parameters and lambdas. A conditional binding still requires a possible failure.
- A variant of a single-variant enum can bind its payload when the payload pattern is exhaustive. A test for `None` covers type `None`. The range `..=2147483647` covers `i32`. It leaves larger `int` values uncovered. An exhaustive set of alternatives can use refutable patterns individually.
- Follow [RFC 0027](0027-pattern-alternatives.md) for binding names, types, mutability and unreachable alternatives. All alternatives bind the same names with the same types and mutability. Ignore `_`. Each parameter binding is immutable, even in a later alternative.
- The annotation of an ordinary `let` or parameter applies to the whole pattern. For example, `let Result::Ok(n) | Result::Err(n): Result<i32, i32> = result;` binds one integer. Parenthesize an individual type test, as in `(A { x }: A) | (B { x }: B)`. In a conditional binding the colon keeps its existing meaning as a type test on the preceding branch. Group the alternatives to test the whole group.
- `@` binds more tightly than `|`. Use `row @ (A::Left(n) | A::Right(n))` for a label on the whole argument. Component names are local to the function and subsequent defaults. Patterns neither select an overload nor change the number of arguments.
- Evaluate the subject once. Select the first matching branch within each group in source order. Project a shared field once when every alternative reads the same path. When paths differ, test the branches before reading their payloads. Nested alternatives can still restrict a branch. A closure captures the selected values using the usual rules.
- Use the existing expansion and work limits for coverage. Resolve aliases and enum declarations independently of source order and respect each file's imports.

## Alternatives and costs

A one-arm `match` already expresses these bindings. It adds a new scope, and its projected names are unavailable to a later parameter default. A rule limited to single-variant enums would leave the same diagnostic conflict for exhaustive alternatives, `None` and full ranges. Reusing coverage adds checking work for alternatives. A pattern that takes its value from different fields also needs runtime selection.

## Compatibility

This admits previously rejected programs. Existing uses of `match`, `if let`, `while let` and `let ... else` keep their coverage and ordering. The same calling convention and tagged values work on both targets. Adding a variant to an enum can make a binding incomplete, just as it can make a `match` incomplete. Add an alternative supplying the same bindings or use a conditional form.

## Verification

Compare all binding sites with conditional bindings and one-arm matches. Check overlapping alternatives, aliases, labels, later defaults, imports, source reordering, captures and discarded fields. Reject incomplete coverage, unreachable branches, extra names, inconsistent types or mutability, and overlarge combinations. Run the guide and compare results with equivalent matches across both backends.

## Open questions

A parameter pattern could have a separate argument label in future. This proposal retains `name @ pattern` for callers that need a label.

## Decision and evidence

Accepted. Ordinary and conditional bindings now agree about whether a pattern can fail. The [execution tests](../tests/conformance/exhaustive_bindings.rs) cover each binding site, and [coverage tests](../tests/patterns.rs) compare every nonempty subset of the nine boolean pair patterns with all four possible inputs.

Of 3,936 generated pattern and subject combinations, 2,198 covered their input. The prototype agreed with conditional checks and one-arm matches in all seven binding contexts. A test with `(0 | 1, n) | (n, _)` showed why a nested test must survive when it chooses the field. The revised prototype returns `7` for `(7, 5)` on both targets.
