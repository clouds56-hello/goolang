# RFC 0155 · Streaming training batches

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Loop sources](0131-loop-sources.md), [standard library](0140-standard-library.md), [Python contexts](0148-python-contexts.md)

## Problem

The byte language model currently loads a whole text file and transfers every
byte token to the training device. A corpus can be larger than either memory
budget. Reading disjoint chunks independently would lose the training examples
that cross each boundary and change the batches when the read size changes.

## Guide

Run the existing example with the sequential sampler. The tiny read size
exercises boundaries even on the embedded corpus.

```sh
GOO_SAMPLER=stream GOO_CHUNK_CHARS=3 GOO_STEPS=16 goo run workloads/byte_lm -t python
```

Expect one loss report for update 16 and a comparison on the first batch.
Set `GOO_CORPUS` to a seekable UTF-8 text file for a larger run. A file with
only 16 encoded bytes has no next-byte label for a full context. Supply at
least 17 bytes after newline conversion.

The underlying operation is also useful without PyTorch.

```rust
use std::iter::{window_blocks, windows};

fn main() {
  let (blocks, tail) = [1, 2, 3, 4, 5, 6, 7].window_blocks(3, 2);
  assert(blocks == [[1, 2, 3, 4], [3, 4, 5, 6]]);
  assert(tail == [5, 6, 7]);
  println(tail.windows(3));
}
```

```text
[[5, 6, 7]]
```

## Rules

- `std::iter::window_blocks<T>(items: [T], width: i32, size: i32)` returns
  `([[T]], [T])`. Both dimensions must be positive, as for `windows` and
  `chunks`. Group consecutive width-item windows by `size`, starting at zero.
  For each full group return its contiguous input segment, with the overlap
  stored once within the group. Drop one input item per window emitted. Return
  the unconsumed suffix, including the overlap for the next window.
- Prepend this suffix to the next chunk. At end of input its complete windows
  form the last, possibly empty group. The suffix has fewer than `size`
  windows and at most `width - 1 + size - 1` items. Empty input produces
  two empty lists. Sizes up to the maximum `i32` are valid, even when adding
  them would overflow.
- `GOO_SAMPLER=random` is the default. It keeps the complete corpus on the
  selected device and samples with replacement. `stream` reads at most
  `GOO_CHUNK_CHARS` decoded characters per call (default 4096, range
  1 through 65536). The embedded text is also available as a stream. File
  reads use strict UTF-8 and universal newlines, like the existing text load.
  Encode each decoded chunk as UTF-8, allowing contexts to split code points.
- For `N` bytes after conversion, a pass has `N - 16` examples. Example `i`
  uses bytes `i..i+16` with labels `i+1..i+17`. Train in order with groups of
  up to 16 examples. A short group makes one update with its actual size.
  Rewind only if another update is requested. No window spans two passes.
  Fail on a pass with no examples. Input and decode errors propagate.
- The first batch is also the fixed probe. Using it for evaluation leaves the
  first training update intact. `GOO_STEPS` counts updates. Timing includes
  subsequent reads and counts the actual number of context tokens processed.
  The file context closes on completion, early stop and exceptional exit.
- Streaming requires eager execution. Reject `GOO_CUDA_GRAPH=1` with this
  sampler because replay would bypass the host reads and assumes fixed
  shapes. Reject unknown samplers and out-of-range stream read sizes.

## Alternatives and costs

Uniform random access to normalized text needs a byte index or a preprocessing
pass. Sequential reading trades shuffling for predictable I/O and stable order.
A packed block lets PyTorch expose overlapping rows with `unfold`. It repeats
`width - 1` items between blocks. For the model's fixed dimensions, the
resident corpus data scales with one read and bounded context and batch
storage. The public helper collects the blocks for one call, so callers should
pass bounded chunks and account for overlap when choosing group size.

## Compatibility

No syntax, package resolution or target ABI changes. The helper runs on Wasm,
CPython and native. The training workload needs PyTorch on CPython or a
Python-enabled native host. Existing runs keep their sampler and checkpoints.

## Verification

Compare packed blocks and the final suffix with a whole-input reference across
chunk sizes, Unicode, mixed newlines, exact multiples, short and empty inputs.
Check error propagation and file closure, compare real CPU training updates and
checkpoints across hosts, and measure peak memory and throughput as files grow.

## Open questions

Shuffle buffers, persistent resume positions and distributed sharding need
separate contracts. They do not affect the order of a sequential pass.

## Decision and evidence

Use sequential packed blocks because a complete pass visits each window once
and changing the read size preserves the optimizer inputs. The
[portable fixture](../tests/fixtures/window_blocks.goo) matched 7,350 cases
per host on Wasm under Bun and Node, CPython 3.12 through 3.14 and native.
The [CPU comparison](../tests/streaming.py) verified the rows, labels, token
count and exact saved weights against a whole-file run. It also checked
short data, decode errors, early stopping and interrupted updates. The
[measurements](../workloads/byte_lm/README.md#stream-a-text-file) include
two complete passes and an early stop on a 128 MiB file. CUDA execution
was unavailable for this review.
