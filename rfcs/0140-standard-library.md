# RFC 0140 · A portable standard library written in Goo

**Status** Implemented
**Opened** 2026-12-19
**Related work** [File modules](0082-file-modules.md), [Uniform calls](0083-uniform-calls.md), [Two targets](0003-targets.md)

## Problem

Adding a collection algorithm currently tends to require changes to the type checker and emitters. Training data preparation needs operations such as mapping each input to a variable number of tokens and batching the resulting stream. Ordinary Goo functions can already express these operations. Users should be able to import them into one file or block and use the same code on either target.

## Guide

```rust
use std::iter::{flat_map, chunks};
use mod std::stats;

fn main() {
  let ids = [1, 2, 3].flat_map(n => [n, n + 1]);
  println(ids.chunks(4));
  println(stats::mean([1.0, 2.0, 3.0]));
}
```

```text
[[1, 2, 2, 3], [3, 4]]
Option::Some(2.0)
```

Calling `ids.chunks(4)` in another file requires its own import. Use `use std::iter::chunks;` in that file or in the block containing the call. A receiver method retains priority in either ordinary spelling. To select the module function directly, use `ids.std::iter::chunks(4)` or `std::iter::chunks(ids, 4)`.

## Rules

- Bundle the sources of the `std` package with the compiler. The package uses the language's ordinary parser, type checker, generics, visibility and linker. Load it for an import or direct path to a bundled file. Building a program from a standalone file or an in-memory package needs no external source tree or manifest entry.
- Give each requesting package access to the same definitions. Require the module component in standard library paths, including `pub use`. A short path like `std::chunks` would make future additions in unrelated modules a source of ambiguity. `use mod std::iter as it;` binds the module. A module alias never brings its members into unqualified scope. [RFC 0297](0297-standard-namespace.md) extends this rule to built-in types and prelude operations, including `std::num::int` and `std::iter::sum`.
- A declared dependency named `std` or a local module tree rooted at `std` retains its existing meaning throughout its package. Rename it to opt in to the bundled library there. Other packages in the graph make their own choice.
- Keep declarations out of the prelude. Check all library bodies together. Link only reachable declarations into the artifact. Host exports and the manifest dependency count are unchanged.
- `iter::flat_map` maps list items once each from left to right and joins the resulting lists in order. `iter::chunks` splits a list into groups of the requested size, keeping a final short group. `iter::windows` collects every overlapping full window with a stride of one. Both sizes must be positive. Invalid sizes fail an assertion even on empty input.
- `stats::mean` and `stats::variance` take lists of floats and return optional floats. Empty input yields `Option::None`. Variance uses the population denominator. Operations use Goo's floating-point semantics on every target.

## Alternatives and costs

A compiler intrinsic can optimize a fused traversal but makes each change depend on every backend. Ordinary functions let us test the library independently and make opportunities for compiler improvements visible. Bundling the sources adds compiler size and some checking time for users of the library. A disk-only package would tie every compiler installation to a particular directory layout.

## Compatibility

No new syntax or keyword is needed. Existing code can keep local modules, dependency keys and function names. The compiler supplies a specific library revision. Upgrading it can change the available imports. Target-specific facilities such as access to installed Python packages belong behind a separate, explicit interface.

## Verification

Compile the guide with CPython and Wasm. Cover block imports, aliases, shadowing, re-exports through local dependencies, duplicate import paths, private reachability, declaration order, invalid sizes, large bounds, empty input and side effects. Check that unused imports have no effect on emitted artifacts and that the compiler works away from this checkout.

## Open questions

An iterator that evaluates lazily and a contiguous numeric array each need their own semantics. These functions operate on ordinary lists.

## Decision and evidence

The local design discussion favored idiomatic Goo APIs with explicit access to Python packages. This proposal tests that boundary on data preparation and statistics.

The [library](../std/src), [import tests](../tests/packages/standard.rs) and [cross-target tests](../tests/conformance.rs) exercise these rules. The [training pairs example](../examples/token_batches.goo) uses all three sequence operations without adding any compiler intrinsics.
