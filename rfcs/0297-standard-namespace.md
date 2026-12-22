# RFC 0297 · The standard namespace and explicit calls

**Status** Implemented
**Opened** 2026-12-22
**Related work** [Uniform calls](0083-uniform-calls.md), [Bundled library](0140-standard-library.md), [CPython acceleration](0295-python-i32-addition.md), [Typed HIR](0296-typed-hir.md)

## Problem

A shopping cart can define `sum(self)`, a checkout module can define
`sum(cart)`, and the language supplies `sum(prices)`. A caller needs to
choose among them without breaking a chain or renaming a public function.

## Guide

The prices add up to 10. The cart applies a coupon worth 2. Checkout
adds 3 for delivery.

```rust
struct Cart { prices: [i32], coupon: i32 }

impl Cart {
  fn sum(self) -> i32 { self.prices.std::iter::sum() - self.coupon }
}

// Checkout adds a delivery fee of 3.
fn sum(cart: Cart) -> i32 { cart.sum() + 3 }

fn main() {
  let cart = Cart { prices: [2, 3, 5], coupon: 2 };
  println(cart.sum(), cart.::sum(), cart.prices.std::iter::sum());
  println(sum(cart), ::sum(cart), std::iter::sum(cart.prices));
}
```

```text
8 11 10
8 11 10
```

Both lines select the same three operations. The ordinary call prefers the
method, `::sum` selects the function in this file, and `std::iter::sum` selects
the standard operation. In `goo hir` the first two calls point to different
declarations. The third has the label `std::iter::sum`.

A module path names a particular file. Use `prices.std::iter::chunks(2)`
or `use std::iter::chunks;` followed by `prices.chunks(2)`. Writing
`prices.std::chunks(2)` fails because `chunks` belongs to `iter`.

## Rules

- Keep [ordinary lookup](0083-uniform-calls.md#rules) for `f(x)` and
  `x.f()`. An eligible method on `x` has priority. A mismatch on the
  selected method is an error.
- `::f(x)` and `x.::f()` start at the nearest lexical binding. They can
  reach a callback, a block import, a file declaration or import, or the
  prelude. A non-callable binding produces an error. These forms bypass
  receiver methods, fields and dynamic Python attribute lookup.
- `module::f(x)` and `x.module::f()` select a function by path. Respect
  visibility, file aliases and package boundaries. Neither spelling
  introduces an unqualified name. A path never searches other modules for
  a match. A module alias still denotes one module.
- Expose the prelude's callable operations and named built-in types under
  `std::`. A lexical binding called `sum` cannot intercept `std::iter::sum`.
  Imports, aliases and public re-exports keep the original operation or
  type. When a caller writes `use std::iter::sum as total;`, `x.total()` checks
  for a method named `total` first. `x.::total()` skips that check.
- Bundled Goo files also support direct paths, including
  `std::collections::Sequence<T>` and `#std::logging::debug(x)`. Load
  the shared Goo package when a file path is requested. A call to
  `std::iter::sum` alone needs no bundled source. A local module tree or
  dependency named `std` owns that namespace within its package. A
  visible module alias named `std` selects its file within its scope.
- Each built-in has one [public module](../docs/standard_library.md#built-in-names-by-module).
  The prelude makes its short name available in lexical scope. The
  root of `std` contains modules. Reject `std::sum` and suggest
  `std::iter::sum`. A single module can provide operations implemented
  in the compiler and functions defined in Goo, such as `sum` and
  `chunks` in `std::iter`.
- Evaluate each operand once in source order. A dot supplies the first
  argument before the remaining arguments. The lexical prefix reads
  a mutable callback before its arguments, while the chained form reads
  it after its left operand. Explicit selectors require a call. Use an
  ordinary name or path such as `std::iter::sum` to pass a function as a value.

## Implementation choices

The standard API defines the result, errors and effects. A portable
algorithm can live in a Goo module. The compiler can lower an operation
directly when it needs type information or can avoid materializing an
intermediate collection. A backend can call shared runtime code or a
matching host operation. For example, [wrapping addition](0295-python-i32-addition.md)
can use a PyO3 helper on CPython with a bytecode fallback.

A host implementation must preserve the Goo contract, including numeric
width, empty inputs, evaluation order, aliasing, exceptions and callback
effects. Keep target-specific capabilities explicit. Access to arbitrary
Python packages still goes through [Python interop](../docs/python.md).
An optimization needs behavioral tests and measurements on its intended
workload. Changing a spelling alone gives no performance guarantee.

## Alternatives and costs

A dedicated symbol for standard operations would shorten some calls but
would need another rule for nested modules and aliases. Ordinary paths
cover both. The leading `::` selects lexical lookup and leaves `#name(...)`
for expression macros and `#[name]` for attributes. The cost is that
readers must learn the difference between `.f()` and `.::f()`.

## Compatibility

Existing ordinary call priorities are unchanged. Code that declares its
own `std` module or dependency retains it. The standard API remains
unstable. Individual functions can change with their documentation and
tests. Use an RFC for module boundaries, language rules and backend
contracts.

## Verification

Run the [example](../examples/call_selection.goo) on CPython, Wasm and
native Linux. Check alias collisions, missing and private names, block
scope, type inference, callback evaluation order and HIR targets. Compare
the emitted CPython and Wasm artifacts for a direct sum and its aliases.

## Open questions

Additional re-exports and optimizations can be evaluated as concrete
workloads need them. This decision requires no new runtime entry point.

## Decision and evidence

The language discussion favored explicit function selection in chains and
access to compiler operations through the same paths as Goo code. The
[lookup tests](../tests/conformance/uniform.rs), [package tests](../tests/packages/standard.rs)
and [HIR tests](../tests/cli/hir.rs) exercise these decisions.
