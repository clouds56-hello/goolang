# RFC 0137 · Type argument placeholders

**Status** Implemented, extended by [0139](0139-type-parameter-defaults.md)
**Opened** 2026-12-18
**Related work** [Explicit type arguments](0019-explicit-type-arguments.md), [Union context](0028-union-context.md), [Argument context](0099-argument-context.md), [Named callbacks](0105-named-callbacks.md), [Contextual parameters](0134-contextual-callbacks.md)

## Problem

A failed operation carries a reason, but its result type also includes the type of a successful answer. In `fail::<i32, str>("sold out")` the reason already supplies `str`. The caller needs to choose only the success type. On the success path the opposite position may be missing.

## Guide

```rust
fn fail<T, E>(reason: E) -> Result<T, E> {
  Result::Err(reason)
}

fn main() {
  let ticket = Result::<_, str>::Ok(42);
  let missing = fail::<i32, _>("sold out");
  println(ticket.unwrap_or(0), missing.unwrap_or(0));
  let next: (str) => Result<int, str> = fail::<_, str>;
  println(next("closed").unwrap_or(1));
}
```

```text
42 0
1
```

The ticket gets its success type from `42`. The failure gets its error type from the message. The type of `next` tells Goo that the saved function produces a `Result<int, str>`.

With `let missing = fail::<_, str>("sold out");` the compiler has no way to choose the success type. Replace the first `_` with `i32`, or annotate the binding as `Result<i32, str>`. To leave the choice of both types to inference you can omit the whole group when the context provides enough information.

## Rules

- In an expression path, `_` can stand for one entire argument of `::<...>`. Every position still counts for arity. An in-scope generic parameter named `_` retains its meaning. Type declarations, nested types such as `Option<_>` inside a type argument and patterns keep their existing syntax.
- Resolve written types at the call site and keep them fixed. The ordinary rules for arguments, constructor payloads, record updates, result context, lambdas and `using` callbacks supply missing types. A fixed type can select a single compatible member of an expected union. A stored value retains its type.
- Apply the rule to direct and uniform calls, function values, bound methods, structs, variants, aliases and generic collection constructors. An associated path can have two groups, as in `Boxed::<_>::convert::<str>(...)`. An alias uses its own parameters in their declared order. A receiver supplies its owner's arguments.
- With one parameter layout, an explicit choice can reach a nested argument. If `read<A, B>` takes `(A, B)`, `read::<int, _>((1, "tea"))` checks `1` as `int` and infers `str`. Keep the existing limits on type expansion and on how far inference looks ahead.
- Use the existing lookup order, including receiver priority and lexical visibility. Filter overloads by the number of written types before matching arguments. Multiple candidate layouts keep their usual shared context. An overloaded call or reference must have a unique best match.
- Require each placeholder to have a type, including a parameter absent from the selected signature. When there is no evidence, point to the unresolved position where possible. A saved function has one concrete signature at the point of use. A stored function already has a fixed type and cannot take a type argument list.
- Preserve source evaluation order, the number of evaluations, the shared generic body and the host calling convention. A fully written and an inferred application with identical bindings emit the same code on both targets.

## Alternatives and costs

Accepting a shorter list would only help callers omitting trailing arguments, and could change how overloads of different generic arities are distinguished. Named type arguments would make parameter names part of an API. Placeholders keep positions visible at the cost of extra punctuation and additional type checks for partial applications.

## Compatibility

Expressions that previously failed with an unknown type `_` can succeed. Existing declarations that use `_` as a type parameter and calls without a type argument list keep their previous behavior. The syntax tree already represents the spelling. Resolution and type checking handle it before either backend runs.

## Verification

Run the guide and compare partially and fully specified applications across both backends. Cover aliases, projections, multiple groups, nested literals, fixed caller parameters, unions, callback references, method priority, module boundaries, reversed declarations and side effects. Reject bad arities, conflicting evidence, misplaced placeholders, ambiguous references and unresolved results. Check large types and retained closures.

## Open questions

Should partial type annotations such as `let answer: Result<_, str>` be accepted in future? This proposal only covers arguments in expression paths.

## Decision and evidence

Keep `_` local to a single expression argument so a caller can choose either side of `Result` without changing arity or evaluation. The [ticket example](../examples/tickets.goo) shows both positions. The [execution tests](../tests/conformance/type_holes.rs) cover both types of call, nested evidence and fixed union alternatives. The [type checks](../tests/specialization.rs) reject unresolved and inconsistent positions. The [package tests](../tests/order.rs) compare the emitted bytes with fully typed controls in different file orders.

The prototype matched 24,576 explicitly typed controls across WebAssembly and all three supported Python bytecode versions. A nested tuple and a computed dictionary exposed cases where a written type could be lost. Both now use the known parts of a type to check the original expression once.
