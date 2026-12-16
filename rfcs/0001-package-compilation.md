# RFC 0001 · Package compilation and declaration order

**Status** Implemented
**Opened** 2026-12-16

## Problem

Moving a helper below its caller or splitting a program across files should preserve its meaning. Mutually recursive functions should work without forward declarations. The unit of compilation is the **package**.

## Guide

A package has a `Goo.toml` at its root.

```toml
[package]
name = "parity"
version = "0.1.0"
```

In `src/main.goo`, use a function defined anywhere in the package.

```rust
fn main() {
  println(even(limit));
}

const limit: i32 = base + 1;
fn odd(n: i32) -> bool { n != 0 && even(n - 1) }
```

In `src/math/parity.goo`, refer back to the first file.

```rust
fn even(n: i32) -> bool { n == 0 || odd(n - 1) }
const base: i32 = 41;
```

Running the package prints `true`. Exchanging the filenames or reversing the top-level declarations preserves this result. A second ordinary definition of `even` anywhere in the package is an error. Rename it or give distinct signatures to explicitly declared `multi fn` candidates.

## Rules

- A manifest selects all regular UTF-8 `.goo` files recursively below its `src/` directory. Ignore symbolic links and stop at nested package roots. Each file parses independently. A comment or block must close within its own file.
- Find the closest enclosing manifest from a path inside the package. Passing the root, manifest, a source subdirectory or a member file selects the same package. A loose `.goo` file outside any package source tree forms an anonymous single-file package. A directory needs a manifest.
- Files and subdirectories organize code. All package declarations share a scope. `pub` controls external visibility. Package-local declarations remain available to every member.
- Collect **all** item names before resolving aliases, field types, constant dependencies, or signatures. Collect the complete set of signatures before checking bodies. Resolve overloads using argument types. A tie is an error. There is no last-definition-wins rule.
- Resolve constants through their dependency graph and diagnose cycles. Function call cycles are legal. Cycles made purely of type aliases are errors. Struct and enum names provide nominal type identities.
- `let` bindings start after their initializer. Argument evaluation, statements and pattern arms have source order. This RFC removes ordering constraints on package declarations only.
- At most one zero-argument `main` is allowed. A package without one can build as a library. Checking includes private items even when unused. Each backend receives the whole checked program.
- Sort paths for predictable diagnostic order. Keep file identity and original line and column in errors. Semantic results must survive any permutation of declarations and files.

## Alternatives and costs

An explicit file list adds maintenance whenever a file moves. Source-order lookup is simple but makes cross-file recursion awkward. A shared scope makes names easy to find and puts pressure on naming in larger packages. Introducing namespaces or package dependencies would merit a separate RFC.

## Compatibility

This defines the first package format. There is no previous file-level visibility contract to migrate.

## Verification

Test both targets with the parity example, reordered and renamed sources, calls preceding overloaded functions, types and constants in later files, and library exports. Reject duplicates, alias cycles, constant cycles and references to later local bindings. Verify diagnostics for malformed files and that nested packages stay separate.

## Decision and evidence

The package-wide scope and order independence follow the project owner's request. The manifest, directory layout and visibility rules are initial design choices.

[Package discovery tests](../src/package.rs) exercise member selection and nested packages. The [CLI permutation test](../tests/cli.rs) compares both output streams and both binary artifacts after moving declarations. The [artifact-order test](../tests/order.rs) shuffles 20 declarations through 64 layouts and checks application and test artifacts for WebAssembly and all three CPython formats. The [checker tests](../tests/check.rs) cover cross-file conflicts, dependency cycles and long chains.
