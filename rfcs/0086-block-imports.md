# RFC 0086 · Imports inside blocks

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Packages](0001-package-compilation.md), [Local dependencies](0020-local-dependencies.md), [Receiver methods](0057-receiver-methods.md), [File modules](0082-file-modules.md), [Uniform calls](0083-uniform-calls.md)

## Problem

A store has a special way of adding up prices for an invoice. Importing its `sum` at file scope changes the meaning of `prices.sum()` in every function in that file. Qualifying every call works but loses the dot spelling. A smaller scope lets a reader see exactly where a different rule applies.

## Guide

In `src/main.goo`, keep the usual `sum` in `main` and bring the store’s rule into `invoice`.

```rust
fn main() {
  let prices = [12, 8];
  println(prices.sum(), invoice(prices), sum(prices));
}

fn invoice(prices: [i32]) -> (i32, i32) {
  use store::sum;
  let regular = prices.sum();
  let sale = {
    use store::discounted as sum;
    sum(prices)
  };
  (regular, sale)
}
```

In `src/store.goo`, the regular price includes shipping. A sale gives a small discount and free shipping.

```rust
fn sum(prices: [i32]) -> i32 { subtotal(prices) + 3 }
fn discounted(prices: [i32]) -> i32 { subtotal(prices) - 2 }
fn subtotal(prices: [i32]) -> i32 { prices.fold(0, (n, price) => n + price) }
```

```text
20 (23, 18) 20
```

Both calls in `main` use the prelude. Only the expression that computes `sale` uses `discounted` as `sum`. The call `prices.discounted()` in `main` would fail. Write `store::discounted(prices)` there or add `use store::discounted;` to that function.

## Rules

- A statement block can include `use` declarations with the same package paths, groups, aliases and visibility checks as [file imports](0082-file-modules.md). This includes blocks in lambdas, parameter defaults, conditional branches, loops and match arms. A single-expression arm needs braces to hold declarations. A record, set or dictionary literal cannot contain a declaration.
- A declaration covers the entire enclosing block, including earlier expressions and nested blocks. Moving a `use` within that block preserves lookup. The condition of an `if` and the input of a `for` are outside their body blocks. A function signature and its defaults are outside its body. A lambda uses the scope where its expression occurs. A default initializer uses the scope of its declaration even when a different module calls the function.
- Keep receiver methods first for both `item.f()` and `f(item)`. Local bindings and parameters, including captured bindings, take priority over imported declarations. Search imports from the innermost block outward, then use the file scope and prelude. An imported name hides an outer declaration of the same spelling. After selection, a type or arity error stays with that declaration. A qualified function call still pins the chosen function.
- Functions, overload groups, constants and types can be imported. An alias for a type supports its constructors, variants and members. A type or import that shares a name with a file takes priority in a member path only within its scope. The explicit `package::` path remains available. An import path always selects a declared item. It cannot select a different import.
- Reject two imports with the same local name in one block, including duplicates in a group. Use `as` to distinguish them. Keep the file import checks for built-in type names, `_` and external visibility. In a function keep type parameter names available. Inside an `impl` also preserve `Self` and the name used for the implementation target. Choose a different alias if an import would hide one of these names.
- A `use` executes no instructions and introduces no variable. It can follow a `return`. Check the import even if the block is never reached or the name goes unused. Existing rules for statement order, captures, empty results and garbage collection continue to apply. Neither target needs a runtime module loader.

## Alternatives and costs

A qualified path works for a single call. A file import under a longer alias also works for chains. Both are still available. A statement-order rule would let two `use` declarations change a name halfway through one block. Whole-block scope follows file declarations and lets the compiler diagnose duplicates before checking calls. A nested block makes each change of meaning visible.

Resolving a path such as `Price::new()` may depend on a later import that hides `Price.goo`. The parser must recognize those names before interpreting a path and restore the previous meaning on leaving the block. The compiler already retains file and byte positions for every source reference.

## Compatibility

Only explicit imports opt in. Existing `use` bindings, calls to a function named `use` and paths such as `use::read()` keep their meanings. Package discovery, the public interface and both binary formats stay the same. A block import cannot make a name available to another file, a neighboring function or a sibling branch.

## Verification

Run the guide and its rejected call. Check both call forms with reordered and grouped imports, aliases, nested shadows, type and module name collisions, method priority, callback captures, generic arguments and defaults. Exercise missing and private names, conflicting imports and neighboring blocks. Compare application and test artifacts under source permutations on Wasm and each Python target. Stress many disjoint scopes and deep nesting.

## Open questions

[RFC 0103](0103-named-reexports.md) adds re-exports of selected public names at file scope. A block import always stays local.

## Decision and evidence

Keep imports as declarations with whole-block scope. They reuse the same package and dependency resolver as file imports. The [parser](../src/parser/imports.rs) handles ambiguous paths before it sees a later import. In the Rust syntax API, `Module.imports` still holds file imports and `Module.block_imports` groups the new declarations by source span. The [binder](../src/package/imports.rs) selects a binding at the source location of a reference. No new statement or backend operation is needed.

The [guide and CLI tests](../tests/cli/modules.rs) cover the working example, nested type and file names, escaped callbacks, dependency defaults and existing uses of the word `use`. The [package tests](../tests/packages.rs) check invalid imports, missing names and diagnostics. A plain field read no longer suggests importing a free function. The [order tests](../tests/order.rs) compare all four formats with grouped, unused and late imports. A separate generated package with 480 nested blocks and 1,440 local imports matched fully qualified calls in 96 binary comparisons. See the [judging panel](../examples/panel/src/main.goo) for a method and a block import with the same name.
