# RFC 0317 · Per-block pipeline bounds

**Status** Implemented
**Opened** 2026-12-30
**Related work** [Physical grids](0314-block-kernels.md), [tile constants](0316-tile-parameters.md)

## Problem

In causal attention, the first query block can see fewer keys than
the last. A mask inside the score calculation still loads every key
and executes every matrix product. At length 512 with 32×32 score
tiles, 120 of 256 tile pairs per head are wholly masked. The backward
pass needs both a prefix of the keys and a suffix of the queries.

## Guide

Choose a half-open interval of the original pipeline. This example
sums each input row with its immediate neighbors. Intersection with
the row axis handles both edges.

```rust
use python::torch;
use python::torch::Tensor;

#[kernel(tile)]
pub fn neighbor_sum(x: Tensor, empty: bool) -> Tensor {
  let (batch, rows, width) = x.shape;
  let out = tile::empty_like(x);
  with grid = tile::kernel(tile::reverse(rows), batch, threads: 32) {
    let (row, b) = grid;
    let part = tile::alloc_shared([width]);
    let total = tile::alloc_fragment::<f32>([width]);
    tile::clear(total);
    let limit = if empty { row - 2 } else { row + 2 };
    for i in tile::pipelined(rows, start: row - 1, end: limit, stages: 2) {
      tile::copy(x[b, i, 0], part);
      for j in tile::parallel(width) {
        total[j] = total[j] + part[j];
      }
    }
    tile::copy(total, out[b, row, 0]);
  }
  out
}

fn main() {
  let x = torch::ones([1, 4, 32])$Tensor;
  let y = neighbor_sum(x, false);
  println(y[0, .., 0].tolist());
  println(bool(neighbor_sum(x, true).any()));
}
```

Expect `[2.0, 3.0, 3.0, 2.0]` and `false`. The second call asks for a
reversed interval. No iteration runs, so the sum keeps its initial
value. For a pipeline over `tile::ceildiv(n, BN)`, the bounds count
tiles of `BN` elements. Use `end: tile::ceildiv(limit, BN)` to include
the tile containing the last element below `limit`. An expression
such as `end: limit / BN` fails because division produces a float.

The launch maps physical block zero to the last logical row. The
neighborhood calculation and copies use that row throughout. With
`tile::reverse(tile::ceildiv(m, BM))` the first physical block handles
the last query tile, even when that tile has fewer than `BM` rows.
The compiler rejects `tile::pipelined(tile::reverse(rows))`. Reordering
the accumulation inside a block could change its result.

## Rules

- A physical grid extent may have one `tile::reverse(count)` wrapper.
  Its only argument is a dimension or a `tile::ceildiv` partition.
  Bind the logical index as `count - 1 - physical_index`. This bijection
  preserves the partition, launch size, bounds and one-writer check.
  Every use sees the same logical index on CUDA, CPU and CANN. This
  specifies no ordering or synchronization between blocks.
- `tile::pipelined(count, start: lo, end: hi, stages: depth)` accepts
  each named argument at most once and in any order. The physical
  partition still comes from `count`, a tensor dimension or its
  ceiling division by a fixed tile size. Depth defaults to 1 and
  must be a constant from 1 to 4.
- `start` defaults to zero and `end` defaults to the physical tile
  count. Execute exactly the original indices `i` satisfying both
  `0 <= i < count` and `lo <= i < hi`. Bounds can be negative, reversed
  or outside the axis. Copies use the original index and partition.
- Check bounds in launch scope before introducing the loop variable.
  Every lane in the block sees the same bounds. Dimensions, grid
  coordinates, integer literals and tile constants are indices.
  Index addition, subtraction, negation, multiplication, `tile::min`
  and `tile::max` preserve that kind. An `if` with two index branches
  also preserves it, including through a `let` binding. Index
  intermediate values must fit signed 32-bit arithmetic.
- `tile::ceildiv(index, size)` and `tile::floordiv(index, size)` round
  toward positive and negative infinity respectively. Require a positive
  constant divisor. Rounding must work at both ends of the signed
  index range. The backend widens the addition in ceiling division
  before narrowing the quotient. Floating-point and boolean expressions
  cannot directly bound a pipeline.
- An explicit bound permits zero iterations. A scratch write inside
  that loop cannot establish initialization after it. A full pipeline
  over a nonempty tensor keeps the previous initialization rule.
  Each output still has one complete write outside the loop.
- The host specializes shapes and flags as before. CUDA emits a
  TileLang pipeline. CPU and CANN use the same interval in a serial
  loop. Python bytecode and native extensions share the adapter.
  Standalone Wasm retains its tensor boundary.

## Alternatives and costs

A predicate on each score remains necessary for diagonal tiles.
Using only that predicate spends work on unreachable tiles. A
general range in place of the physical count would lose the
partition needed to check copy offsets. Keeping the count and
narrowing its interval preserves the partition. Different trip counts
can leave blocks idle, so proportional speedups are not guaranteed.

## Compatibility

Existing full pipelines keep their meaning. Conditional expressions
with two integer branches now stay integral through lowering. Use a
floating-point branch or ordinary division for floating-point results.
This change is confined to physical tile programs.

## Verification

Check both bounds, clipped tails, reversed and empty ranges, short
multi-stage loops, and errors for unknown indices, float bounds and
uninitialized scratch. Compare causal and unmasked forward and
backward passes against independent PyTorch expressions, including
rectangular inputs, and inspect device IR. Compare full Byte LM
optimizer steps with PyTorch attention.

## Open questions

Should the compiler suggest which grids would benefit from reversal?

## Decision and evidence

The December 31 revision adds explicit grid reversal for unequal
trip counts. Later queries visit more keys. Assigning those queries
to smaller block indices reduced the tail of the forward and dQ
sweeps on an RTX 3080 Ti. The key sweep already starts with the
longest interval. An explicit mapping keeps the compiler independent
of the mask and avoids arbitrary arithmetic at transfer origins.

The design keeps the attention rule in the kernel. Every physical
pipeline can use the same interval checks. The [forward](../examples/transformer_kernels/src/flash.goo)
and [backward](../examples/transformer_kernels/src/flash_backward.goo)
programs express the causal rule in Goo.

The [compiler tests](../tests/cli/tilelang_bounds.rs) compile the guide,
reject invalid programs and check the original copy partition.
The [device checks](../tests/fixtures/check_tile_bounds.py) exercise
short and empty two-stage loops, rounding near the maximum index and
explicit non-square attention schedules on CUDA. The
[training tests](../tests/fixtures/check_transformer_kernels.py)
compare with PyTorch SDPA on CPU and CUDA. See the
[RTX 3080 Ti measurements](../examples/transformer_kernels/README.md#byte-lm-measurements)
for costs. B200 and Ascend source generation passed. Execution remains
unverified on both devices.
