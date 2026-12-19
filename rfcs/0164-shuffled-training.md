# RFC 0164 · Shuffled training with bounded memory

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Streaming batches](0155-streaming-training.md), [JSON Lines training](0162-jsonl-training.md), [seeded sampling](0163-seeded-random.md)

## Problem

Loading every possible training window on the device limits corpus
size. Sequential reads conserve memory but consecutive windows share
most of their input. A training run should be able to mix nearby
examples reproducibly while reading a large file once per pass.

## Guide

Shuffle groups of up to two batches from the [three-document
shard](../workloads/byte_lm/train.jsonl). These commands need a Python
environment with PyTorch. The native build also needs the matching
development files and Clang on Linux.

```sh
GOO_CORPUS=workloads/byte_lm/train.jsonl GOO_CORPUS_FORMAT=jsonl GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=2 GOO_SEED=42 GOO_STEPS=3 goo run workloads/byte_lm -t python
GOO_CORPUS=workloads/byte_lm/train.jsonl GOO_CORPUS_FORMAT=jsonl GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=2 GOO_SEED=42 GOO_STEPS=3 goo run workloads/byte_lm -t native
```

There are 25 overlapping examples. Update one uses 16 of them, starting
at byte offsets 4, 21, 24 and 18. Update two uses the remaining nine.
The third update starts the next pass with offsets 11, 21, 14 and 22.
Both commands print the loss on the same first batch before and after
the three updates.

For a single group, this portable program shows the order independently
of the model.

```rust
use std::random::Random;

fn main() {
  let offsets = [i for i in range(25)];
  let (first, next) = Random::new(42).shuffled(offsets);
  let (second, _) = next.shuffled(offsets);
  println(first[..4], second[..4]);
}
```

```text
[4, 21, 24, 18] [11, 21, 14, 22]
```

`GOO_SHUFFLE_BATCHES=0` is invalid. Use `1` to reorder only the
examples within each batch or `GOO_SAMPLER=stream` to preserve order.

## Rules

- `GOO_SEED` defaults to 42. Accept unsigned decimal ASCII digits
  in the range 0 through 9223372036854775807, including leading zeros.
  Use this seed for PyTorch initialization in every sampler. The random
  sampler keeps its existing PyTorch draw order.
- Add `GOO_SAMPLER=shuffle`. Only this sampler reads
  `GOO_SHUFFLE_BATCHES`, default 16, an unsigned decimal integer from
  1 through 256. Report the setting name and bounds before training on
  invalid input. This sampler requires `GOO_CUDA_GRAPH=0` for the same
  reason as sequential streaming.
- Read and normalize text and JSON Lines exactly as in the sequential
  sampler. Within a pass, divide the `N - 16` overlapping windows into
  successive groups of up to `16 * GOO_SHUFFLE_BATCHES` windows.
  A window contains 17 consecutive bytes for 16 inputs and labels.
  No window or group crosses a pass boundary. Keep the final partial
  group. Reject a pass with fewer than 17 bytes.
- Start a separate `std::random::Random` with the same seed. For each
  group use `shuffled` on the ascending list of row indices and retain
  the returned state for the next group, including across rewinds.
  Consume one word per window. Preserve each window's internal order.
  The shuffle depends on the normalized bytes' length, group size and
  seed. It is independent of read size, device and PyTorch RNG use.
- Train on up to 16 selected rows per update in permutation order.
  Only the last update of a pass may be short. Count its actual tokens
  when reporting throughput. Use the first batch as the fixed probe
  and again for update one. Start timing after the initial probe.
- Prepare a group before using its first batch. A malformed record
  needed to fill the group fails the run even if only one update was
  requested. No subsequent group or pass needs to be requested on an
  early stop. Physical reads can still fill the usual input buffers.
  Preserve the existing cleanup and checkpoint rules.
- Bound memory by the record and read limits, packed windows for the
  current read, one shuffle group and model resources. Sorting indices
  needs space proportional to the group size. The device can keep
  overlapping rows in a view and select a minibatch at a time.

## Alternatives and costs

A single shuffle over the entire file offers global mixing but needs
all rows or a seekable index. Local groups preserve data locality and
cover every example once per pass. Larger groups require more read-ahead
before the first update. They can mix examples across adjacent batches
but cannot move a row between groups. Reordering 16 rows inside a
single batch alone changes little for a permutation-invariant loss.

## Compatibility

The default sampler, model seed, checkpoint keys, context width, model
and optimizer are unchanged. Existing users may set `GOO_SEED` to
select another initial state. Reproducible sampling does not guarantee
identical floating-point operations across devices or library versions.

## Verification

Check the guide and compare complete batches, labels, counted tokens
and CPU checkpoints with an independent reference on CPython and
native. Cover different seeds, repeated runs, multiple passes, a short
last group, small and large reads, both formats, invalid settings,
read-ahead errors, early termination and failed updates. Rerun existing
training checks. Measure memory and throughput as input size changes.

## Open questions

A global multi-shard order, distributed partitioning and resumable
optimizer checkpoints are separate design choices.

## Decision and evidence

Implemented in the [trainer](../workloads/byte_lm/src/main.goo).
The [batch cursor](../workloads/byte_lm/src/batches.goo) draws from
one group of windows at a time. It gathers only the rows required for
the next update. The guide gave fixed probe loss 5.7543 to 5.2585 on
both CPython and native with CPU PyTorch 2.15.0.

The [workload tests](../workloads/byte_lm/src/checks.goo) verify each
input and label through a short group and a rewind. An
[independent sampler](../tests/streaming.py) ranks positions by their
ordinal across complete passes. It checks batches, probes, throughput
counts and saved weights for text and JSON Lines, including 258 updates
through the maximum group and a one-row tail in FP32 and BF16. Earlier
failures within a group and a bad record in a later group are tested
separately.

The [benchmark](../scripts/benchmark_streaming.ts) compares each input
against its plain text equivalent and a 128 MiB prefix run against a
complete smaller file. See the [guide](../workloads/byte_lm/README.md#shuffle-windows-while-streaming)
for throughput, measured process memory and the trade-off between
group size and mixing.
