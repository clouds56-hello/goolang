# RFC 0168 · Packed byte windows for training

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Streaming batches](0155-streaming-training.md), [JSON Lines training](0162-jsonl-training.md), [shuffling](0164-shuffled-training.md)

## Problem

A byte-level language model consumes octets. Currently a chunk of
text becomes a list of `i32` elements before the trainer constructs
a tensor. This expands every byte into a list slot. The native host
also constructs a Python integer for each slot. Retaining the original
bytes through window packing makes it possible to pass one contiguous
buffer to a numerical library.

## Guide

Import the existing operations from `std::iter`. A block with two
width-three windows needs four bytes. The next block starts two bytes
later. The suffix keeps the overlap and an incomplete group.

```rust
use std::iter::{window_blocks, windows};

fn main() {
  let (blocks, tail) = b"abcdefg".window_blocks(3, 2);
  assert(blocks == [b"abcd", b"cdef"]);
  assert(tail == b"efg");
  assert(tail.windows(3) == [b"efg"]);
  let (next, rest) = (tail + b"h").window_blocks(3, 2);
  assert(next == [b"efgh"]);
  assert(rest == b"gh");
  println(next[0].len(), rest.len());
}
```

```text
4 2
```

Use `bytes(buffer)` to take a snapshot of a `bytearray` or
`memoryview` first. Calling `buffer.window_blocks(3, 2)` directly on
either of those types is an error. A width or group size of zero fails
at run time. Use a size of one for one window per block.

## Rules

- Add the following public overloads in the same module as the generic
  list operations. Apply ordinary lexical imports, argument checking,
  receiver priority and evaluation order. No new prelude names.
  - `windows(items: bytes, size: i32) -> [bytes]`
  - `window_blocks(items: bytes, width: i32, size: i32) -> ([bytes], bytes)`
- Measure widths, offsets and overlap in bytes. Binary data can include
  zero and any non-UTF-8 sequence. A window may split a Unicode scalar.
- Use the same positive sizes and exact boundaries as for lists. For
  width `w` there are `max(0, len - (w - 1))` windows. Return all of them
  from `windows`. For `window_blocks`, round that count down to a multiple
  of `size`. Pack those windows in groups by slicing from the first
  window's start through the last one's end. Return the remaining bytes
  starting at the rounded count, even when there are no complete blocks.
  Avoid adding a very large width to an offset until a block exists.
- Implement both operations in portable Goo. Keep the list functions,
  their parameter names and explicit generic arguments available.
- The training workload keeps text and extracted JSON Lines bytes
  packed until converting them to PyTorch token IDs. Existing callers
  can still use `sequences(tokens: [i32], device: str)`. Add
  `byte_sequences(tokens: bytes, device: str)` for a byte corpus with
  at least 17 tokens. Both return overlapping windows of 17 `torch.long`
  elements on the requested device. Changing the sampler's input
  representation must preserve minibatches, labels and seed consumption.

## Alternatives and costs

Packing list elements only at the tensor boundary still pays for every
list slot while reading the corpus. Returning views from the standard
library could avoid copying the slices but would retain the entire
input while any small slice remains live. The eager slices follow the
existing list operation. Use bounded reads for long inputs.

A writable Python buffer avoids exposing a read-only string to mutation.
The initial unsigned-byte tensor can share that buffer. Converting to
`torch.long` allocates new storage. The native host also copies Goo
bytes into Python. This workload does not promise end-to-end zero copy.

## Compatibility

Existing list uses, text normalization and the public list API continue
to work. The new overloads follow ordinary explicit imports, including
imports with aliases. There are no changes to the runtime ABI. Only
the training workload needs Python and PyTorch.

## Verification

Run the guide on Wasm, CPython bytecode and native Linux. Compare packed
and list blocks with every expected row across read sizes, widths and
group sizes. Check empty data, partial tails, large valid sizes, negative
sizes, overload selection, explicit arguments and reordering. Check all
256 token values, overlapping strides, dtype and post-collection behavior
on both Python hosts. Compare streaming and random training against
independent PyTorch examples, shuffled checkpoint parity and measurements
of data preparation time and peak memory.

## Open questions

Direct interoperation with arbitrary typed buffers and a zero-copy
numerical kernel boundary are separate design decisions.

## Decision and evidence

Adopted the two overloads and a shared boundary calculation in
[`std::iter`](../std/src/iter.goo). The [portable comparison](../tests/fixtures/window_blocks.goo)
checks each block, suffix and row against the list implementation in
7,350 read and batching cases. [Conformance checks](../tests/conformance.rs)
cover the guide, explicit generic calls and invalid inputs. The
[order test](../tests/order.rs) reexports the overloads under aliases
and reverses the modules and their declarations.

The [training workload](../workloads/byte_lm/src/corpus.goo) now feeds
a writable Python byte array to PyTorch. The
[integration test](../tests/byte_lm.py) overwrites the staging bytes,
forces collection and verifies every octet and the final storage size.
CPU FP32 and BF16 runs matched the [independent reference](../tests/streaming.py)
on text and JSON Lines, including labels, partial groups and checkpoint
tensors. On 4 MiB of encoded input, the [five-process measurements](../workloads/byte_lm/README.md#prepare-token-ids-from-bytes)
showed a median preparation time of 27.708 ms on CPython and 30.450 ms
on native Linux. Earlier examples kept identical bytes in all 545
artifacts. Both build profiles reproduced them.
