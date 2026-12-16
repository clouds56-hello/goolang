# RFC 0012 · Limits for scalar expansion

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Primitive values](0009-python-primitives.md), [buffers](0011-ranges-and-buffers.md)

## Problem

A few bytes of source can request an enormous result. The compiler and Wasm already bound computed scalar values. Some equivalent CPython instructions try the requested allocation directly. This makes a small bad input capable of exhausting memory on one backend.

## Guide

```rust
fn main() {
  let count = 1n << 100;
  println((-1n) ** count, 0n << count, -8n >> count);
  println(("🌙" * 3).len(), (b"go" * -3).len(), ("" * count).len());
  println(bytearray(4).hex());
}
```

The output is

```text
1 0 -1
3 0 0
00000000
```

`1n << 134217728` would require 134,217,729 magnitude bits. Both backends must reject it. A constant initializer using it produces a diagnostic.

## Rules

- Use the existing scalar evaluator's limit of 16 MiB. Measure integers by magnitude bits, strings by UTF-8 bytes and buffers by octets.
- Check the length before repeating text or bytes or constructing `bytes(n)` or `bytearray(n)`. Repeating an empty value or using a nonpositive count yields an empty result. A negative buffer length remains an error.
- Reject an integer power, left shift or multiplication before allocation when a lower bound on its size already exceeds the limit. Check the exact magnitude of the result when the lower bound is insufficient. The limit also applies to computed `int` results from ordinary arithmetic. Integer shifts and exponents must remain nonnegative. Preserve the fast cases for bases zero, one and negative one and shifts of zero.
- Maintain fixed-width `i32` semantics. A compact `range` can still describe more elements than would fit in a scalar. These rules concern individual results. A program can exhaust resources by retaining many values, creating large collections or requesting heavy computations.

## Alternatives and costs

Relying on host allocation failures makes large requests machine-dependent. The checks add a few operations to CPython bytecode. They reuse the limit of the existing evaluator and preserve the interpreter's global configuration.

## Compatibility

CPython programs that previously succeeded with a larger result now fail at the same boundary as the Wasm target for these operations. No syntax or public function signature changes.

## Verification

Exercise both targets at the boundary, reject excessive requests without printing partial results, and confirm that large counts producing small values still work. Test the guide directly from this document.

## Decision and evidence

Use one [shared limit](../runtime/src/scalar.rs). [CPython bytecode checks](../src/python/emit/limits.rs) reject excessive requests before eager allocation and check computed integer magnitudes. The [conformance suite](../tests/conformance/primitives.rs) runs the guide, constructs a 16 MiB buffer, handles counts larger than a machine word, and rejects excessive lengths, powers, shifts and UTF-8 repetitions.
