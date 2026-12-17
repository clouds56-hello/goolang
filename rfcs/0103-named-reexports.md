# RFC 0103 · Explicit public re-exports

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Local dependencies](0020-local-dependencies.md), [File modules](0082-file-modules.md), [Uniform calls](0083-uniform-calls.md), [Block imports](0086-block-imports.md), [Module aliases](0089-module-aliases.md), [Type identity](0095-nominal-type-order.md)

## Problem

A package may want one file to list the public types and operations that callers commonly use together. Moving a function to a deeper module then requires changing only this list. An ordinary `use` cannot do this. It introduces a name in its own scope and leaves a sibling's lookup untouched. A wrapper can provide another name, but has to repeat type parameters, labels and defaults.

## Guide

In `src/main.goo`, import just the names needed at each call site.

```rust
use api::{Cart, sum};

fn main() {
  let cart = Cart { prices: [3, 5] };
  println(sum(cart), cart.sum(), api::sum(cart));
  {
    use api::delivered;
    println(cart.delivered(), delivered(cart, fee: 4));
  }
}
```

In `src/api.goo`, select the public names to offer.

```rust
pub use shop::orders::{Basket as Cart, with_fee as sum};
pub use shop::orders::with_fee as delivered;
```

In `src/shop/orders.goo`, define the type, its method and the delivery calculation.

```rust
pub struct Basket { prices: [i32] }

impl Basket {
  pub fn sum(self) -> i32 { self.prices.sum() }
}

pub fn with_fee(order: Basket, fee: i32 = 2) -> i32 {
  order.sum() + fee
}
```

```text
8 8 10
10 12
```

`Cart` is another spelling of `Basket`. Both `sum(cart)` and `cart.sum()` call its method. The path `api::sum(cart)` explicitly selects the delivery calculation. The inner block imports that calculation under a second name. Moving `cart.delivered()` outside the block fails. The declaration in `api.goo` alone adds nothing to the lexical scope in `main.goo`.

Changing `pub use` to `use` makes the binding private to `api.goo`. Changing `pub fn with_fee` to `fn with_fee` also fails. Even in the same package, only a public declaration can be re-exported.

## Rules

- At file scope, `pub use path::name;` introduces `name` throughout that file and offers it to callers as a public member of the file. Accept groups, trailing commas and `as` aliases as for `use`. A renamed member offers just its chosen name. Reject `pub use` in blocks and `pub use mod path;`. A file named `mod.goo` still supports `pub use mod::item;`.
- Resolve a path from the package source root or a direct dependency, with the usual `package::` escape. A local module alias cannot start an import path. A target must be a public declaration or a public re-export. A private declaration remains available within its package by path or ordinary import. A plain import never becomes a member of its file.
- Collect declarations before resolving re-exports. Follow public chains independent of declaration and file order. Reject a cycle of names, including a reference to itself. Two files can still refer to each other as long as each forwarded name reaches a declaration. Keep package dependency cycles invalid.
- A name in the exporting file must be distinct from other declarations and imports there. Retain the rules against `_` and shadowing built-in types. Resolve ordinary file and block imports against the resulting file members. Block imports can shadow a file binding.
- A short dependency import such as `use shop::Cart;` must reach one distinct public declaration. Count multiple paths to the same declaration once, including paths through different packages that share a dependency. When two distinct public declarations share the name, require an explicit module path. A caller may use a forwarded name from a direct dependency without gaining access to the rest of its dependencies.
- Keep the original declaration's identity, signature, defaults, constants, type arguments and methods. A re-exported type has the same priority as a declared type over a deeper file. When `api::Cart` is a type, `api::Cart::new()` selects its member and `package::api::Cart::new()` selects the file's function. Forwarding a function called `Cart` gives it no type members.
- Visibility of methods and permission to add an `impl` still depend on the package that defines the type. Resolve both spellings of a uniform call using [RFC 0083](0083-uniform-calls.md). A re-export does not open a module, contribute an overload or make a free function available in an unrelated scope.
- Reuse the same code and data on both targets. Keep the entry point, tests, host exports, symbol spelling, nominal type ordering and union tags independent of re-exports. Write a public wrapper in the root package to create a new host function.

## Alternatives and costs

Publishing every `use` would expose helpers unintentionally and let a private edit create an ambiguity in a downstream import. A wildcard would also allow additions to another module to change the local candidate set. Requiring individual names makes the surface explicit. Long chains can make origins harder to find. A cycle or private target should point to the import involved.

## Compatibility

Existing programs keep their scopes. The new form begins with `pub`, a reserved word. The contextual names `use` and `mod` retain their other meanings. Rust callers constructing `syntax::Import` supply a new `public` field, set to `false` for an ordinary file or block import. No new runtime operation is needed.

## Verification

Run the guide on both backends. Compare direct and forwarded spellings across reordered files, declarations and dependency trees in all four binary formats. Exercise private targets and methods, foreign implementations, same-name and renamed exports, module aliases, contextual identifiers, type and file collisions, patterns, constants, callbacks, labels, defaults, tests and host symbols. Check long chains, cycles, diagnostics and reproducibility in a fresh checkout.

## Open questions

Should public overload groups be available to source callers even when a host export needs a single signature? This proposal keeps the existing restrictions on `pub multi fn`.

## Decision and evidence

Proposed after reproducing the missing member error for an ordinary import. The same program using the original declarations directly prints the expected amounts on both targets.

The [parser](../src/parser/imports.rs) records visibility for each selected name. The [binder](../src/package/imports/reexports.rs) consumes pending names iteratively in dependency order. The local spelling points to the original definition and retains its defining package. This keeps host exports, type identities and implementation permissions stable. During review, a forwarded enum and a deeper file sharing its name exposed an ambiguity in patterns. The [package reader](../src/package.rs) checks provisional type paths after binding and repeats parsing when a path actually selects a file.

The [guide tests](../tests/support/guides.rs) run the example on both targets. [Package tests](../tests/packages/reexports.rs) exercise visibility, missing names, cycles, implementation permissions and diagnostics. [Module tests](../tests/cli/modules.rs) cover type paths and patterns. [Dependency tests](../tests/cli/dependencies.rs) check shared declarations and host boundaries. [Artifact tests](../tests/order.rs) compare forwarded and direct calls in every application and test format.

Independent checks matched 23,600 binaries across 2,950 generated packages and diagnosed cycles of 65,536 names with a 1 MiB stack. The [trail planner](../examples/trail/src/main.goo) shows a route type and two operations exposed by one dependency through [its guide module](../examples/trail/packages/hikes/src/guide.goo).
