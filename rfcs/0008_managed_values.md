# RFC 0008 · Automatic memory management

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Target interfaces](0003_targets.md) and [public constants](0006_public_constants.md)

## Problem

The previous WebAssembly arena kept temporary objects until a scalar-returning function finished or a host reset its instance. Long loops could exhaust memory. Goolang needs automatic reclamation and a clear rule for sharing values on both targets.

## Guide

Values can be shared freely between variables, functions and closures. Rebinding a variable leaves previous values intact.

```rust
fn main() {
  let mut words = ["sun", "moon"];
  let original = words;
  let first: () => str = () => words[0];
  words = words.append("star");
  for i in 0..100000 {
    let scratch = [str(i), "temporary"];
    assert(scratch.len() == 2);
  }
  println(first(), original.len(), words.len());
}
```

This prints `sun 2 3`. Calling a function never consumes the caller's value. Writing `original = words;` would fail because `original` is immutable.

## Rules

- Automatic memory management is a language guarantee. There are no ownership transfers, borrow checks, lifetime annotations or explicit deallocation in Goolang. `let mut` permits local reassignment. Captures retain values as they were when the closure was created.
- CPython manages the lifetime of native values. WebAssembly uses a non-moving tracing collector. Active frames, host allocations, and exported values held by the host are roots. Trace through aggregates and closures. Cycles that become unreachable can be reclaimed. Collection timing is unspecified.
- The WebAssembly collector may conservatively retain a value if a word coincides with its address. An object's address stays valid while reachable. Static literals live for the entire instance.
- Hosts can request a collection with `goo_collect()` and inspect the current managed allocation count with `goo_live()`. They may release a retained result with `goo_release(pointer)` when done. Each dynamic result is retained once per export call. `goo_alloc` buffers last until `goo_reset()`. Reset invalidates all dynamic pointers and clears abandoned frames after a trap. These are host facilities. Ordinary Goolang never calls them.
- Keep the single-package rules, existing scalar semantics and current aggregate layouts. The only runtime import allowed for generated modules remains WASI output.

## Alternatives and costs

Ownership and borrowing would introduce a second set of source-level usage rules and conflict with the project's GC direction. A non-moving collector keeps data addresses stable for hosts. It needs root tracking, memory for bookkeeping and time for tracing. Linear memory pages can be reused after collection, even though the memory's byte length never shrinks.

## Compatibility

The new host names become reserved for exports. Clients using `goo_reset` at request boundaries can keep that pattern. Existing source files need no changes.

## Verification

Run the guide on both targets. Force multiple collections while values survive through records, function calls, lists, tail recursion and escaping closures. Exercise a long allocating loop and verify bounded heap growth. Check host result retention, release, reset, static storage and recovery from a trap. Verify that both engines can instantiate a pure library without imports.

## Decision and evidence

The language uses automatic memory management on both targets. The [collector](../runtime/src/heap.rs) and [generated root frames](../src/wasm/code.rs) implement these rules for WebAssembly. [Host tests](../tests/wasm.rs) run on Node.js and Bun. [Cross-target tests](../tests/conformance.rs) run the guide and check shared values through closures and recursive calls.
