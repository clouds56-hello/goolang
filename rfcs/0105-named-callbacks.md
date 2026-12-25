# RFC 0105 · Named callbacks from expected types

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Overloads](0007-union-dispatch.md), [Explicit type arguments](0019-explicit-type-arguments.md), [Callback context](0046-callback-context.md), [Associated functions](0056-associated-functions.md), [Bound methods](0058-bound-methods.md), [Uniform calls](0083-uniform-calls.md), [Shared parameter types](0102-shared-parameter-types.md), [Public overloads](0104-public-overloads.md)

## Problem

`label(7)` selects the integer overload. Writing `[2, 4].map(label)` fails even though `map` already knows it will pass a single `i32`. A lambda works, but `n => load().adjust(n)` would also run `load()` once per item. A bound method can capture the receiver once.

## Guide

```rust
multi fn label(n: i32) -> str { f"#{n}" }
multi fn label(on: bool) -> str { if on { "on" } else { "off" } }
fn keep<T>(x: T) -> T { x }

struct Gauge { zero: i32 }
impl Gauge {
  multi fn adjust(self) -> i32 { self.zero }
  multi fn adjust(self, n: i32) -> i32 { self.zero + n }
}

fn main() {
  let print_id: (i32) => str = label;
  let g = Gauge { zero: 1 };
  println(print_id(7));
  println(", ".join([2, 4].map(g.adjust).map(keep).map(label)));
  println("/".join([true, false].map(label)));
}
```

```text
#7
#3, #5
on/off
```

The annotation on `print_id` selects one function. In the first list the element type supplies the input to `adjust`, `keep` and `label` in turn. In the second, `map` selects the boolean overload. Each list can use the same name even when the functions come from another file via `use`.

`let mark = label;` still has two possible meanings. Write `let mark: (bool) => str = label;` or wrap a call in a lambda, as in `let mark = (b: bool) => label(b);`.

## Rules

- Resolve the name in the ordinary lexical scope. A local binding wins over an import. A qualified path can name an accessible free function, associated function or unbound method. Reading `g.adjust` still gives a field priority and only a visible receiver method can supply a missing field. A free function available for dot calls does not become a field.
- Keep the type of a value that already has a single fully specialized signature. Otherwise use a complete expected function type, including the sole function member of a union, or a callback context with every input known. An available result constrains the reference too. Without enough context the existing requirement to choose a single signature explicitly still applies. Use the usual rules for lambdas, argument evidence and shared overload hints. Never search combinations of overloads across expressions.
- Filter by explicit type arguments first. For `Type::method` include the receiver. For `g.method` bind the owner from `g` and exclude that first argument from the function type. All remaining parameters count, including defaults, in declaration order. Labels belong to direct calls.
- Match the whole input list and any known result exactly. Infer parameters structurally across those positions with a single set of bindings. Respect caller type parameters, receiver arguments, alias projections and explicit choices. Require every owner and member parameter to be bound and the resulting types to be valid. A function taking `i32 | str` cannot stand in for `(i32) => str`. Use `n => label(n)` when a direct call needs to inject a union tag, omit an argument or adapt the result.
- Under [RFC 0307](0307-multiple-dispatch.md), a `multi fn` group can satisfy a callback with a union or live Python input. Its complete callback signature stays fixed. Each invocation dispatches within that group, with the same coverage and result checks as a direct call. Bound receivers are still captured once.
- Among matches choose a signature whose declared parameters are strictly more specific than every other match by the ordinary overload relation. Use the projected parameters before inference, including any receiver. Reject missing or incomparable choices. Return types constrain a function value with a known signature. They do not break ties in direct calls.
- Create the existing closure for the chosen declaration. Evaluate a bound receiver once at that point and preserve its value through reassignment and garbage collection. Only the selected branch creates a callback. Calls on Wasm and CPython use the ordinary erased calling convention.

## Alternatives and costs

Explicit wrappers cover more adaptations. They repeat the argument list and may change evaluation frequency. Searching overloads of the consumer and the callback together would make adding an unrelated overload harder to reason about. Exact matching keeps the search local and avoids implicit argument conversions at every invocation.

## Compatibility

[RFC 0111](0111-prelude-callbacks.md) applies the expected signature to bare prelude names.

This extends the single-signature requirements for references in RFCs 0019, 0056 and 0058. Existing explicit choices and direct calls keep their meaning. No syntax, package lookup, host export or bytecode changes are required.

## Verification

Execute the guide and explicit equivalents on both targets. Cover input-only and complete context, missing context, result-only parameters, conflicting substitutions, generic callers, imports, aliases, overload ordering, field shadowing, receiver effects, union layout, defaults and direct-call ambiguity. Compare artifacts after reordering files and declarations and exercise deep expressions with limited stacks.

## Open questions

Leave inference from incomplete input lists and implicit wrappers for later proposals.

## Decision and evidence

A known output is part of the expected function type. This lets `let empty: () => [int] = make_empty;` infer the element type. Input-only consumers can still select the most specific matching function. A direct call continues to use the argument types for overload selection.

The [reference checker](../src/check/calls/references.rs) matches signatures after projecting aliases and checks the winner against all other matches. The [argument preview](../src/check/related/arguments.rs) preserves the position of fixed callbacks and can defer a reference until a later argument supplies its inputs. For example, a selected callback can give an earlier `Option::None` its payload type. A fully bound union in an alias must be compared after expansion even when the member has parameters left to infer.

The [execution tests](../tests/conformance/named_callbacks.rs) run the guide, test receiver effects and distinguish field reads from direct calls. The [specialization checks](../tests/specialization.rs) and [package tests](../tests/packages/public_overloads.rs) cover incompatible or hidden choices. The [order tests](../tests/order.rs) compare applications and test programs and the [collection fixture](../tests/fixtures/callbacks.goo) retains 12,000 bound methods through host collection. The [seat labels example](../examples/seat_labels/src/main.goo) uses free and bound overloads from a local dependency.
