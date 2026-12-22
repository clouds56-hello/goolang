# RFC 0083 · Uniform calls and lexical lookup

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Expressions and dispatch](0002-language-core.md), [Named arguments](0043-named-arguments.md), [Associated functions](0056-associated-functions.md), [Receiver methods](0057-receiver-methods.md), [Bound methods](0058-bound-methods.md), [File modules](0082-file-modules.md)

## Problem

A reader should be able to change `sum(items)` to `items.sum()` and keep the selected operation. A function in another file should only participate when the caller brings it into scope. When a type defines its own `sum(self)`, that method should take priority. The two spellings already support reading a chain of operations from left to right, so Goolang can retire the pipe operator.

## Guide

In `src/main.goo`, import two functions from `src/metrics.goo`.

```rust
use metrics::{sum, scale};

fn main() {
  let cart = Cart { prices: [2, 3, 5] };
  println(sum(cart), cart.sum(), metrics::sum(cart));
  println(::sum(cart), cart.::sum(), cart.metrics::sum());
  let discount = (price: i32) => price - 1;
  println(cart.sum().scale(2).discount(), discount(scale(sum(cart), 2)));
  println([1, 2, 3].map(n => n * 2).len());
}

struct Cart { prices: [i32] }

impl Cart {
  fn sum(self) -> i32 { self.prices.fold(0, (n, price) => n + price) }
}
```

In `src/metrics.goo`, the free `sum` also adds a service charge.

```rust
use main::Cart;

fn sum(cart: Cart) -> i32 { cart.sum() + 2 }
fn scale(value: i32, factor: i32) -> i32 { value * factor }
```

```text
10 10 12
12 12 12
19 19
3
```

The first two calls use the method. Spelling out `metrics::sum` chooses the imported function explicitly. Both chains on the second line use a local callback and an imported function. Removing `scale` from the import makes both `scale(10, 2)` and `10.scale(2)` errors. You can still write `metrics::scale(10, 2)`.

## Rules

- [Standard paths](0297-standard-namespace.md) follow the same explicit selection rules. `items.std::iter::sum()` bypasses a lexical `sum`, while `items.::sum()` uses it.
- Write `::f(value, args)` or `value.::f(args)` to skip receiver lookup. Resolve `f` in the caller's lexical scope, including a local callback, a visible declaration or import, and finally the prelude. Neither form reads a callable field or a Python attribute on `value`. If the chosen binding cannot accept the call, report the error there.
- Write `value.metrics::f(args)` to select the same module function as `metrics::f(value, args)`. A module path follows the usual visibility and alias rules. It introduces no new names. The dot supplies the first positional argument. Both explicit selectors require a call and allow type arguments such as `value.::f::<int>()`. A specialization like `value.f::<int>()` still checks the receiver first.
- Treat `value.f(args)` and `f(value, args)` as calls with the same first argument. The direct form needs a first positional argument to participate in receiver lookup. Empty calls and calls with only named arguments keep ordinary lexical lookup.
- Look for a receiver method on the first argument’s static struct or enum type, following aliases. Only a declaration with a receiver participates. Keep the usual visibility checks. Once a method group is selected, check its generic arguments, labels, arity and overloads there. A mismatched call reports a method error.
- Otherwise look for a lexical binding, then a declaration or import in the caller’s file, then a prelude operation. A local callable can be a parameter, lambda or saved function. Use the spelling visible in that scope, including an import alias. A nearer binding shadows an outer function even if the binding is not callable. For instance, after `let sum = 3;` both `sum([1, 2])` and `[1, 2].sum()` are errors. Never search sibling modules or the module that defines an argument’s type for ordinary functions.
- Qualified calls explicitly select their target. `metrics::sum(cart)` selects a module function. `Cart::sum(cart)` selects the member of the type. Associated functions without a receiver still require a type path. Reading `cart.sum` without parentheses keeps the field and bound method rules. A stored callable field is specific to the dot form and takes precedence over a prelude operation when no method or lexical function applies.
- Keep contextual types for the first argument, including integer and byte literals, empty lists and callbacks. Bind an implementation’s parameters from its receiver and allow the method’s own parameters after the call name. When the owner is known but some type arguments are missing, [RFC 0099](0099-argument-context.md) allows the selected method's other arguments to complete them. Ordinary generic calls accept the same explicit type arguments in both forms. Named arguments fill the remaining slots and defaults run in declaration order.
- Evaluate each expression once, in source order. In a dot call, evaluate the receiver before reading a local callable and before any remaining arguments. In an ordinary call through a variable, read that variable before evaluating the arguments. A dot call in a parameter default can use a callback from an earlier parameter. Keep early returns, `?` and traversal fusion on the same paths as equivalent calls.
- Remove `|>` from the expression grammar. Reject it at the operator with a suggestion for a dot or ordinary call. Its characters remain valid inside strings, comments and format specifications.

## Alternatives and costs

Looking for free functions first allows an import to change existing method calls. Searching all package files for compatible declarations loses the locality established in [RFC 0082](0082-file-modules.md). Putting methods first makes adding a method observable. A module path lets callers pin a free function, and a type path selects a particular associated function. Dynamic dispatch would require a separate runtime algorithm on both backends. Both backends can continue using the statically selected call.

## Compatibility

This supersedes the pipe syntax in [RFC 0002](0002-language-core.md), the lookup order in [RFC 0057](0057-receiver-methods.md) and the pipe rule in [RFC 0058](0058-bound-methods.md). Rewrite `items |> map(f) |> sum` as `items.map(f).sum()`. Group a compound receiver, as in `(a + b).abs()`. Use `Type::make(input, arg)` for a qualified factory. For a computed callable, save the input in a local first when evaluation order matters. Removing `Binary::Pipe` also affects Rust clients that inspect syntax trees.

## Verification

Run the two-file guide on both targets. Check collisions with declarations, imports, prelude calls, local callbacks and fields. Include hidden siblings, type aliases, private methods, generic and overloaded receivers, named arguments, default expressions and context-sensitive first arguments. Exercise nested calls, long traversal chains, side effects, short-circuiting and migration diagnostics. Compare results and builds across target formats and compiler profiles.

## Decision and evidence

The revised design uses `::` for explicit function selection in both call positions. This allows a chain to choose a lexical or module function without assigning another role to `@`. [Selector tests](../tests/conformance/uniform.rs) exercise lookup and evaluation order. [Python tests](../tests/cli/python_names.rs) cover calls on live values.

Choose a visible receiver method before the lexical function and let explicit paths select a particular declaration. The [checker](../src/check/calls/uniform.rs) keeps both spellings on the same lookup path. A [type preview](../src/check/related/arguments.rs) reuses ordinary evidence for the first argument when a free function wins. It can leave a generic parameter open for the caller to fill. Information collected only to rule out a receiver cannot choose the type of a lexical argument. When an overloaded input could hide a receiver, ordinary checking resolves the input once. The [default expression visitor](../src/check/generated/references.rs) includes a dot selector when an earlier parameter might provide the callback.

Context reaches the built-in after checking for a possible member. For example, if `point` has a `first(self)` method, the type in `let x: Option<i32> = first(id(point));` describes the result of the method. Applying a list hint to `id(point)` would discard that method. Conversely, `bytes([])` and `[].bytes()` both give the empty list an `i32` element type. The [checker tests](../tests/check.rs) exercise both spellings with unrelated methods and callable fields in scope.

A comprehension inside a block or generic call can retain context even when one element is unknown. For example, with a visible `serve` taking `[bytearray]`, the argument in `serve({ [b"tea" for _ in range(2)] })` still receives that type if another module adds `serve(self)` to an unrelated struct. The [scope checks](../src/check/related/scopes.rs) follow pattern bindings in the receiver. Extracting an element or calling a field can produce a real method owner, so the checker resolves such a value before choosing a free function. The rule extends to a callback returned by an `if`, `match` or `loop`. For `second<T, U>(a: T, b: U) -> U`, an unknown type for `a` alone cannot prevent `b` from receiving context.

The [receiver lookup](../src/check/related/receivers.rs) can rule out a name before it knows which overload wins. Consider `select(measure(n), [1]).get(0)` with a lexical `select<T, U>(x: T, rows: U) -> U`. When no possible result of `measure` defines `select(self, ...)`, the expected `Option<int>` still gives `[1]` its element type. Adding `select`, `get` or a callable field to an unrelated record leaves the result unchanged. If any candidate could own the member, the checker resolves the argument before committing to a function. This also preserves the width of arithmetic inside a callback supplied to [a lookup](0107-dictionary-lookups.md).

The [execution cases](../tests/conformance/uniform.rs) cover collisions, generic receivers, defaults, early exits and large range queries. The [package tests](../tests/packages.rs) and [CLI tests](../tests/cli/modules.rs) exercise private methods, explicit paths, aliases and lexical shadowing. The [order tests](../tests/order.rs) compare binaries for direct, dot, mixed and qualified method calls. A generated comparison across 48 modules, with imports, method collisions and overloads, reproduced four binary formats through 12 combinations of call forms and declaration order.
