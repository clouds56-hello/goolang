# RFC 0153 · Tracing calls and inspecting values

**Status** Implemented
**Opened** 2026-12-19
**Related work** [Standard library](0140-standard-library.md), [Macros](0152-compile-time-macros.md)

## Problem

When a training step produces an unexpected loss, it helps to see which
step ran and the value of a selected expression. Adding an extra call
to a data source just for logging can change what the training step sees.

## Guide

```rust
use std::logging::{debug, trace};

#[trace]
fn predict(x: i32) -> i32 {
  @debug(x + 1) * 2
}

fn main() {
  println(predict(4));
}
```

```text
call predict
debug 5
10
```

`debug(x)` asks for an ordinary function. Write `@debug(x)` to expand
the expression macro. Both names require an import.

## Rules

- Bundle `std::logging` with the existing Goo standard library. The
  module exports two ordinary Goo macros. Use the same lexical imports,
  aliases, re-exports and shadowing as for other standard modules.
- `#[trace]` prints `call` and the written function name on one line
  when the body starts, including on recursive entry. Keep the original
  body and result. Apply it to a method or test in the same way.
- `@debug(expr)` evaluates its argument once into a private local, prints
  `debug` and the value on one line and yields that local. The expression
  must have enough information for an inferred `let` and the resulting
  value must support ordinary `println` display.
- Use standard output on Wasm, CPython and native hosts. Neither macro
  requires an imported Python package, extra host interface or runtime
  flag. Both generate printing code, which is invalid in a kernel.

## Alternatives and costs

Built-ins could capture source text and source positions. Library
templates make the behavior inspectable in Goo and keep logging optional.
Instrumented code pays for its output and keeps the inspected value
alive while printing it.

## Compatibility

No names are added to the prelude. Existing programs can use their own
`trace` or `debug`. A dependency or local module tree named `std` keeps
precedence.

## Verification

Run the guide on all targets. Exercise repeated calls, methods, receiver
protocols, single evaluation, early exits, imports and name collisions.
Check the library as a package. Verify that importing a macro without
applying it preserves emitted bytes.

## Open questions

Source labels, configurable output streams and levels can be considered
if a concrete logging application needs them.

## Decision and evidence

The design discussion used `#[trace]` and `@debug(expr)` to distinguish
a declaration macro from an explicit call. Implement both examples with
the same template syntax available to every Goo package.

Both macros live in [logging.goo](../std/src/logging.goo). The
[conformance tests](../tests/conformance/macros.rs) run the guide,
recursive calls and a [gradient update](../examples/trace_training.goo)
with a missing value. [Import tests](../tests/packages/standard.rs)
compare emitted artifacts with and without unused imports.
