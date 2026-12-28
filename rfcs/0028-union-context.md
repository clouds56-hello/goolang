# RFC 0028 · Context from a union member

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Union dispatch](0007-union-dispatch.md), [contextual byte literals](0014-contextual-byte-literals.md), [explicit type arguments](0019-explicit-type-arguments.md)

## Problem

A declaration such as `let value: Result<int, str> | None = Result::Err("missing");` specifies the only possible `Result` type. Repeating both type arguments obscures the error. The same loss of context affects empty lists, dictionaries, anonymous functions and byte literals inside generic records.

## Guide

```rust
struct Parcel<T> { body: T }

fn main() {
  let empty: Option<int> | None = Option::None;
  let packet: Parcel<bytearray> | None = Parcel { body: b"goo" };
  let pages: [[int] | None] = [[], [1, 2], None];
  let callback: ((int) => int) | None = n => n + 1;
  println(empty, packet, pages);
  if let f: (int) => int = callback {
    println(f(41));
  }
}
```

This prints

```text
None Parcel { body: bytearray(b'goo') } [[], [1, 2], None]
42
```

`let x: Option<int> | Option<str> = None;` has type `int | str | None`. Both options share the same absence. By comparison, `let y: Result<int, str> | Result<bool, str> = Result::Err("missing");` leaves the success type ambiguous. Use `Result::<int, str>::Err("missing")` to select one case.

## Rules

- When an expression has an expected union type, a unique member that matches its outer form can supply the usual expected type. Check the completed value against the original union and inject it with the existing tag. Apply this recursively at expression boundaries, including arguments, returns, fields and collection entries.
- For record and enum constructors, match the resolved constructor template against each member. Honor fixed and repeated parameters of aliases. Explicit type arguments always determine the constructed type.
- Match tuple literals and anonymous functions by arity. For lists, dictionaries and sets, match the corresponding collection form. Include comprehensions. A set literal may denote a set or a frozen set. The named constructors `list`, `dict`, `set` and `frozenset` select their respective forms.
- Empty braces still yield unit if the expected union includes unit. Otherwise a unique dictionary member supplies the key and value types. An empty block elsewhere retains the existing block rules.
- When several list types remain for a fresh literal, discard candidates
  incompatible with the written list and tuple nesting or explicit scalar
  literal kinds. This lets `[1, 2.5]` select `[i32 | float]` among
  `[i32]`, `[float]`, `[i32 | float]` and `[[i32 | float]]`.
  Keep computed elements unconstrained at this stage. An empty list
  gives no element evidence. Do not cast an existing list.
- If there is no unique match, keep ordinary inference. An independently typed expression can still select a member. Diagnose missing types when the expression cannot infer them. Do not resolve ambiguity by ordering types, examining alternate overloads, or evaluating an argument more than once.
- Keep the existing integer and byte literal defaults. A selected member can supply context for its children, so a `Parcel<bytearray>` can receive `b"goo"` directly. Existing variables keep their own types. All values retain their target representations and garbage collection behavior.

## Alternatives and costs

Explicit type arguments work for constructors. They leave no direct way to provide a short annotation for an empty literal embedded in a larger expression. Trying every possible typing of a whole expression would require backtracking and could make diagnostics depend on candidate order. Using the written form keeps the decision local. Nested list literals can also rule out alternatives without trying the checker on each candidate.

## Compatibility

This accepts expressions that previously lacked context. Values already assignable to a union keep their member selection. Unit takes precedence for ambiguous empty braces. There is no change to overload ranking, package boundaries, declaration order or the host interface.

## Verification

Run the guide and test aliases, repeated parameters, empty and nested collections, function arity, contextual bytes, comprehensions, effects, explicit type arguments and union injection. Reject ambiguous empty values and mismatched fields. Compare declaration and member orders and execute under both target families.

## Decision and evidence

Choose a member locally and pass the completed value through the existing union conversion. [Execution tests](../tests/conformance/inference.rs) cover the guide, fixed and repeated alias arguments, field evaluation order, nested literals, comprehensions, empty braces and lambda arity. The [checker tests](../tests/check.rs) reverse each union in ambiguous and invalid cases. The [package-order test](../tests/order.rs) checks a constructor with an empty list inside a union alias.
