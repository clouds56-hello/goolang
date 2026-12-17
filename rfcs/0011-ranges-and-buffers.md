# RFC 0011 · Ranges, byte arrays and views

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Managed values](0008-managed-values.md), [primitive values](0009-python-primitives.md), [collections](0010-keyed-collections.md)

## Problem

Host applications pass Python ranges and binary buffers. The old loop-only range syntax cannot be stored or passed to a function. Binary processing needs a way to read part of a buffer without copying it or introducing lifetimes.

## Guide

```rust
fn main() {
  let down = range(10, 1, -3);
  println(down.len(), down[1], down.sum(), 4 in down);
  let mut data = bytearray(b"scale");
  let middle = memoryview(data)[1..4];
  data[1] = 116;
  println(data.decode(), middle.tobytes().decode());
  println("海🌙!"[..2], bytes(range(3)).hex());
}
```

The output is

```text
3 7 21 true
stale cal
海🌙 000102
```

A write through `middle[0] = 65;` fails because views expose read operations in Goolang. An index outside the buffer or a byte value outside `0..=255` fails at runtime.

## Rules

- The type `range` represents a compact [integer progression](https://docs.python.org/3/library/stdtypes.html#ranges). `range(stop)` starts at zero. `range(start, stop)` uses step one. `range(start, stop, step)` permits either direction and excludes the stop. Zero step fails. Bounds, step, elements and length fit `i32`. A larger length fails at construction. Preserve the existing direct loop syntax `for i in a..b` and `a..=b`.
- Ranges support `.start`, `.stop`, `.step`, equality by elements, membership, indexing, `get`, `len`, `bool` and iteration. Compute length, index and membership in constant space and time. Materialize a list only when requested.
- `bytearray` constructs a [byte array](https://docs.python.org/3/library/stdtypes.html#bytearray-objects) from an octet count, a byte buffer or a sequence of integer values. `bytearray()` starts empty. `bytes(data)` makes an immutable byte string. Both check octet bounds. Support byte indexing, safe lookup, iteration, length, concatenation, comparison, hexadecimal display and UTF-8 decoding.
- `data.with_byte(i, n)` and `data.append(n)` return new byte arrays. For a mutable byte-array binding, `data[i] = n;` is shorthand for `data = data.with_byte(i, n);`. Evaluate the array, index and replacement in that order. The original buffer remains usable by other bindings, views and closures.
- `memoryview(data)` constructs a one-dimensional, contiguous [view of unsigned bytes](https://docs.python.org/3/library/stdtypes.html#memory-views) over `bytes` or `bytearray`. Support indexing, `get`, iteration, length, `hex()`, `tobytes()` and `.readonly`. The flag describes the host buffer. Goolang view operations leave it unchanged. A view keeps its buffer alive through automatic collection. A view of a view keeps the same backing buffer.
- Use `xs[start..end]` with lists, strings, bytes, byte arrays and views. Omit either bound to use zero or the sequence length. Bounds must satisfy `0 <= start <= end <= len(xs)`. A string slice counts Unicode scalars. A view slice shares the same underlying storage. The other results have value semantics.
- Public CPython signatures exchange the matching native types. WebAssembly uses compact descriptors with 32-bit words and retains backing storage through the tracing collector. See the [target guide](../docs/targets.md).

## Alternatives and costs

The language's existing value semantics make an indexed update cost a copy. A view keeps the whole backing allocation reachable for as long as any slice needs it. Explicit lifetimes would complicate Goolang's GC model. Strict bounds diagnose reversed and out-of-range slices and agree with existing indexing rules.

## Compatibility

[RFC 0113](0113-range-expressions.md) adds `start..stop` and `start..=last` as compact range values. The stored stop stays exclusive. Direct iterations retain their existing bounds.

[RFC 0098](0098-checked-octets.md) accepts both integer widths for byte values and supports dictionary keys and direct row inputs in buffer constructors.

[RFC 0094](0094-binary-operators.md) extends byte-array literal context through concatenation and repetition and permits a byte view on the right of `+` and `+=`.

[RFC 0080](0080-indexed-updates.md) extends indexed writes with compound operators and covers lists and dictionaries. [RFC 0084](0084-slice-assignment.md) adds slice assignment to lists and byte arrays. [RFC 0110](0110-inclusive-slices.md) supports an inclusive last index.

Reserve the three type names. The new syntax appears inside brackets. Existing list and record assignments keep their meaning. Python hosts must pass ranges in the supported integer domain and views of contiguous unsigned octets.

## Verification

Check compact ascending and descending progressions, empty and extreme ranges, strict bounds, Unicode slicing, sharing after indexed assignment, nested views under collection, source order, target layouts, native host types and error handling.

## Decision and evidence

Use compact ranges and retain the original buffer for every view. Indexed updates preserve the value seen through existing aliases. The [sequence tests](../tests/conformance/sequences.rs) check the guide, extreme steps, evaluation order, invalid conversions and strict slice bounds. The [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) host tests cover storage sharing and lifetime. The [packet example](../examples/sequences.goo) demonstrates an edit with an existing view.
