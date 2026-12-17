# RFC 0006 · Public scalar constants

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Packages](0001-package-compilation.md) and [target interfaces](0003-targets.md)

## Problem

Library authors can declare a public constant, yet a host previously needed a getter to retrieve its value. Both targets already represent the three scalar types.

## Guide

```rust
pub const LIMIT: i32 = base * 2;
pub const READY: bool = LIMIT > 0;
pub const LABEL: str = "限" + "度";
const base: i32 = 21;

pub fn remaining(used: i32) -> i32 { LIMIT - used }
```

A CPython caller reads `limits.LIMIT` as the integer 42. A WebAssembly caller reads `instance.exports.LIMIT.value`. Both can call `remaining(10)` and get 32.

## Rules

- Resolve public and private constants with the same package dependency graph. Use the evaluated value at every Goolang reference, including in library functions.
- Export each `pub const` under its declared name, even if no function refers to it. Keep private constants internal. Reserve the same runtime names as for exported functions. For example, `pub const memory: i32 = 0;` is an error.
- In a CPython module assign a native integer, boolean or Unicode string to a module attribute. Rebinding an attribute in the host leaves the compiled value unchanged.
- In WebAssembly export an immutable `i32` global. Use 0 and 1 for booleans. A string is a pointer to static, length-prefixed UTF-8 data that survives `goo_reset()`. Hosts must treat static data as read-only.
- Type aliases, structs and enums are type declarations. They introduce no runtime exports. A test build only exports the selected tests and runtime support.

## Alternatives and costs

Getters work uniformly but add a call to read each value. Static data keeps constant reads simple. A host with write access to WebAssembly memory can damage the stored bytes.

## Compatibility

The additional names are visible to library hosts. A public constant with a reserved host name must become private or change its name.

## Verification

Compile the guide as a library. Import it on each target, check all values and the private name, then check host rebinding or memory reset. Verify a library with only constants and compare binaries after moving declarations.

## Decision and evidence

The [CPython](../tests/python.rs) and [WebAssembly](../tests/wasm.rs) suites import the example and verify the values and host behavior. The [CLI tests](../tests/cli.rs) compare binary output for reordered packages with public constants.
