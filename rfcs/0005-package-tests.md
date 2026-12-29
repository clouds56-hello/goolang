# RFC 0005 · Tests as package members

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Package compilation](0001-package-compilation.md) and [target behavior](0003-targets.md)

## Problem

Packages need a way to check their own behavior on both targets, including calls to package-private code. Requiring an application entry point would make testing libraries harder.

## Guide

Put a test in any member file. This test can live above its helper or in another file.

```rust
#[test]
fn doubles_negative_values() {
  assert(double(-4) == -8);
}

fn double(x: i32) -> i32 { x * 2 }
```

Run `goo test` on CPython, `goo test -t wasm` on WebAssembly or `goo test -t both` to compare the two. List names with `goo test --list`. Use `--filter negative` to select names containing `negative`.

## Rules

- The Rust-inspired `#[test]` attribute marks a private, ordinary, zero-argument function returning `()`. Generic functions, overloads and the application entry point cannot serve as tests. Test bodies participate in ordinary package checking.
- A normal build uses its regular entry points. A test build uses the selected functions as roots, sorted by name. The package is checked once and compiled once per requested target. The application entry point never runs implicitly during testing.
- Each (test, target) pair runs in a fresh process. A runtime failure marks the test failed. When both targets run, their standard output must also agree byte for byte. Report every failure and exit unsuccessfully if any test failed. A filter with no matches is an error. With no filter an empty suite succeeds.
- Listing tests needs no target runtime. Test artifacts live in a temporary directory. Testing preserves the package's application and library artifacts.

## Alternatives and costs

An in-process harness starts faster. Separate processes isolate traps and let the rest of a suite run after a failure. A fixed naming convention could select ordinary functions accidentally. An explicit marker puts the intent next to the declaration.

## Compatibility

The marker uses previously unused syntax. Compilation still checks every file as part of one package.

## Verification

Exercise a library and an application, running each test on both targets. Check filtering and listing, cross-file private calls, duplicate and invalid signatures, and an assertion failure followed by a successful test.

## Decision and evidence

The [numbers library](../examples/numbers/src/tests.goo) uses the marker on two tests. The [CLI tests](../tests/cli.rs) run the guide and cover mixed outcomes, filtering and isolation. The [checker tests](../tests/check.rs) reject invalid test signatures such as `#[test] pub fn check() {}`.
