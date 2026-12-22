# RFC 0046 · Partial context for callbacks

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Function values and dispatch](0002-language-core.md), [related literals](0029-related-literals.md), [named arguments](0043-named-arguments.md), [fallible iteration](0045-fallible-iteration.md)

## Problem

A collection supplies the type of each item to `xs.map(x => f(x))`. Putting the lambda at the end of a block or in an `if` can lose that information when the result remains unknown. A generic function can also know one callback input and still need an annotation for another. Repeating every input type obscures what the caller needs to provide.

## Guide

```rust
fn main() {
  let values = [1, 2].map({
    let bonus = 3;
    print("prepare ");
    x => x + bonus
  });
  println(values);
  let doubled = true;
  println(values.map(if doubled { n => n * 2 } else { n => n }));
  println(combine(4, (n, text: str) => n + text.len(), "Goo"));
  println(apply(change: match 1 {
    1 => s => s.len(),
    _ => s => s.ord(),
  }, value: "海🌙"));
}

fn combine<A, B, C>(a: A, f: (A, B) => C, b: B) -> C { f(a, b) }
fn apply<T, U>(value: T, change: (T) => U) -> U { change(value) }
```

The program prints

```text
prepare [4, 5]
[8, 10]
7
2
```

The block builds a callback once. Its final lambda captures `bonus` and gets the type of `x` from the list. Both alternatives in `if doubled` get that same item type. In `combine`, the first argument supplies the type of `n`. The parameter `text: str` supplies another type. The return value determines `C`.

As of [RFC 0099](0099-argument-context.md), `combine(4, (n, text) => n + text.len(), "Goo")` can also use the final argument to infer `str` for `text`. If that argument also needs context, give `text` an annotation or specify all three type arguments.

## Rules

- When a call determines the input types of a callback, pass them to any lambda that supplies its value. A complete function type still applies as a whole. A partial signature carries a separate optional type for each input and for the result.
- A declared generic function supplies context when one signature is selected before inspecting the arguments. Substitute the information available at that argument, including type arguments and [named call evidence](0043-named-arguments.md). A position supplies context only if its entire type is known. Each position is independent.
- A lambda must have the requested arity. Check annotations against all known parameter types. Annotate any remaining unknown inputs. If the result type is known, use it for the body, including `return` and `!`. Otherwise infer the result from a tail expression. Check the final function type against the declaration and infer any remaining generic arguments normally.
- In a block, only the final expression inherits the callback context. In an `if` with both branches or a `match`, pass it to each value-producing branch. Conditions, statements, pattern tests, guards and nested lambda bodies see their own ordinary contexts. A branch that leaves the surrounding function contributes no value. A first concrete branch can provide the complete function type to subsequent branches. Incompatible branches are errors.
- An explicit annotation on a parameter in a later result branch may supply an unknown input in an earlier branch. This also works for a collection with an empty input literal. The preview follows result expressions within the same [work limit as related literals](0029-related-literals.md). Local declarations inside the block do not supply parameter annotations to its caller.
- A reducer can supply its item and initial types through parameter annotations. For `fold`, a known nonunion result also supplies context for the initial value. In `try_fold` the initial value can fill the success type of an option or result found in the callback's result expressions.
- Do not infer an argument from the body of its lambda. Do not choose a winning overload from a partial callback signature. A bare `let f = x => x;` still needs a parameter annotation or a declared function type.
- Lower each expression once in written order. Only the selected branch builds a closure. Captures observe the bindings in that branch when the closure is created. These checks introduce no runtime type information or changes to public signatures.

## Alternatives and costs

Requiring full annotations keeps the compiler simpler but makes introducing a local or an alternative change whether otherwise identical code compiles. Rechecking a lambda under different possible types can multiply work and risks duplicating generated functions. Propagating known positions along result expressions preserves ordinary source-order checking.

## Compatibility

These rules accept additional programs. Existing explicitly typed calls keep their meaning. Both backends receive fully checked function signatures and ordinary closure values.

## Verification

Run the guide on both targets. Reproduce blocks, conditionals, match arms, mixed known and annotated inputs, a known result with an unknown input, and callbacks supplied before other named inputs. Exercise unselected effects, early exits, narrowed variables, closures saved after a loop, nested shadowing, diagnostics and shuffled packages. Compare the artifacts of explicit and inferred equivalents.

## Decision and evidence

Keep partial signatures local to the checker. This lets the compiler use known inputs while it infers a callback's result, including when the caller wraps the callback in a block or a conditional. The linked code has the same shape as it does with explicit annotations.

The [execution tests](../tests/conformance/callbacks.rs) cover the guide, generic arguments, effects, early returns and scope. The [diagnostics](../tests/check.rs) check the location of conflicting types. The [package tests](../tests/order.rs) compare the application and test artifacts for inferred and explicit versions. The [host example](../tests/fixtures/callbacks.goo) retains 40,000 callbacks through collection on [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs).
