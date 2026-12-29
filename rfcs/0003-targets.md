# RFC 0003 · One program on two targets

**Status** Implemented
**Opened** 2026-12-16

## Problem

The same package should work as a portable WebAssembly module and a Python bytecode module. Python integer operations and WebAssembly integer instructions can disagree on overflow and signed division.

## Guide

```rust
pub fn quotient(n: i32, d: i32) -> i32 { n / d }

fn main() {
  println(quotient(-7, 3));
}
```

Save the program as `quotient.goo`. Both `goo run quotient.goo` and `goo run quotient.goo -t wasm` print `-2`. A call with a zero divisor fails at runtime. Passing `true` as the divisor fails during type checking.

## Rules

- Default `check`, `build`, `run`, `test` and `wheel` to `-t python`. A plain `goo check` includes Python target checks. Select `-t wasm` for WebAssembly. Use `-t both` with `check`, `build` or `test` to request both backends. The package target leaves [per-function targets](0315-function-targets.md) intact.
- Parse and check once. Lower to a shared representation with explicit evaluation order and resolved calls. Emit each target independently. The resulting artifacts run without the compiler or source files.
- Use signed 32-bit integers. Addition, subtraction, negation and multiplication wrap. Division truncates toward zero. Remainder takes its sign from the dividend. Division by zero and the quotient of the minimum integer by -1 trap. The corresponding remainder for divisor -1 is zero.
- Compare strings by content and output UTF-8. Use lower-case boolean text. Bounds violations fail on both targets.
- Emit WebAssembly binary modules with callable exports. Use WASI Preview 1 for standard output. Emit CPython code objects directly in Rust for a selected minor version. Both targets build without an interpreter. Importing a library exposes public functions. Program startup runs `main` once.
- Support library packages with no entry point. Keep target-specific launcher code outside the language's typing rules.

## Alternatives and costs

An earlier prototype built Python syntax trees with a Python helper. The project reserves Python source for tests and samples, so the compiler now has a Rust assembler and marshal writer. This requires maintaining version-specific opcodes, cache layouts and code object metadata. We use shared conformance cases to catch semantic drift.

## Compatibility

[RFC 0095](0095-nominal-type-order.md) corrects the union tag order for types with file-qualified names. Hosts using these tags should check `goo ir` when rebuilding.

Callers that need two artifacts or a cross-target test comparison must pass `-t both`. Use `goo run -t wasm` to run a package on WebAssembly.

Python bytecode depends on the interpreter version. The bytecode format defaults to CPython 3.14. Select a matching version explicitly with `--python-version 3.12`, `3.13`, or `3.14`. The corresponding bytecode magic numbers are 3531, 3571, and 3627. The initial WebAssembly host interface is documented with the compiler.

## Verification

Test each supported CPython version against a matching runtime and validate WebAssembly in independent engines. Import and call exports, run programs without source, compare output and test overflow, signed arithmetic, string handling, trap conditions, and startup behavior.

## Decision and evidence

The [target guide](../docs/targets.md) documents the ABI. The [CPython](../tests/python.rs), [WebAssembly](../tests/wasm.rs) and [conformance](../tests/conformance.rs) suites check the guide program, standalone execution, host exports and arithmetic semantics.
