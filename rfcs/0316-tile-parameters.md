# RFC 0316 · Constant tile parameters and schedule selection

**Status** Implemented
**Opened** 2026-12-29
**Related work** [TileLang schedules](0313-tilelang-kernels.md), [block kernels](0314-block-kernels.md), [function targets](0315-function-targets.md)

## Problem

A matrix product that runs well with 32 rows per block for a short input
can benefit from 64 rows per block for a square input. Editing a literal
in the body to try each configuration makes comparison awkward. We need
a way to choose the schedule separately from the data, including when a
package serves several devices.

## Guide

This copy has two candidate block sizes and an explicit choice for a
second call. Both calls return all 513 elements.

```rust
use python::torch;
use python::torch::Tensor;

#[kernel(tile, tune: [(128,)])]
fn duplicate<const SIZE: i32 = 64>(x: Tensor) -> Tensor {
  let (n,) = x.shape;
  let out = tile::empty_like(x);
  with block = tile::kernel(tile::ceildiv(n, SIZE)) {
    let part = tile::alloc_fragment([SIZE]);
    tile::copy(x[block * SIZE], part);
    tile::copy(part, out[block * SIZE]);
  }
  out
}

fn main() {
  let x = torch::randn(513)$Tensor;
  println(torch::equal(duplicate(x), duplicate::<128>(x)));
}
```

Expect `True`. The ordinary call uses 64 elements per block on every
device. The second call fixes 128. To compare the two schedules on CUDA,
use `duplicate::<_>(x)`. A call such as `duplicate::<0>(x)` fails during
checking.

To request automatic selection on every ordinary call, replace the
attribute and signature above with these lines. Both sizes are written
out because there is no longer a default.

```rust
#[kernel(tile, tune: [(64,), (128,)])]
fn duplicate<const SIZE: i32>(x: Tensor) -> Tensor {
```

## Rules

- A tile function can declare an ordered list of `const NAME: i32`
  parameters, each with an optional `= N`. Names must be distinct from
  each other and value parameters. Sizes are positive integer literals
  through 2147483647. Keep ordinary type parameters, value defaults and
  `where` clauses out of tile kernels.
- Constants are in scope throughout the schedule. They can set the launch
  thread count or supply a constant in a physical block schedule, subject
  to the existing checks on each use. Each instantiation must preserve
  the parameter and result types and tensor layouts. Tensor dimensions
  still come from the inputs.
- The fallback, framework and device implementations have the same
  ordered constant names. They may choose different defaults and tuning
  lists. Select the exact device before the framework and then the
  fallback. Only that implementation contributes candidates.
- Explicit `::<N, ...>` arguments bind a prefix in declaration order.
  A literal fixes that size. An explicit `_` requests automatic selection
  for that position. Each omitted position takes its declared default,
  or requests automatic selection if it has none. A completely bound
  call always uses a single schedule, including a choice outside the
  tuning list. Ordinary lexical lookup and call rules apply. Constants
  add no host or device arguments.
- `tune` lists complete tuples in declaration order. A complete set of
  defaults contributes the first tuple implicitly. If any position is
  automatic, retain only tuples matching all fixed sizes. Require a
  matching tuple for the ordinary call and for every specialization
  requesting automatic selection. One match requires no measurement.
  Check every tuple even on machines without a GPU. Require distinct
  configurations and at most 32 including any implicit tuple. Report
  invalid schedules at compile time. When checking CUDA tuning choices,
  a CUDA-specific implementation or a pinned CUDA preview, check fixed
  GEMM sizes against the warp count and axis alignment. A generic fixed
  call can run on CPU, so the actual backend checks any remaining
  hardware requirements. No Cartesian product is implicit.
- A tuning declaration promises equivalent results for every valid input.
  With multiple matches on a CUDA cache miss outside graph capture,
  compile them and compare each output with the first schedule's using
  PyTorch's dtype tolerances and matching NaNs. This check can detect a
  mistake, though it cannot prove equivalence on later inputs. Time warmed
  calls with CUDA events on the current stream. Choose the lowest median
  time, retaining declaration order on ties. Surface errors and cache a
  winner only after validation and timing succeed.
- Use the resolved kernel name and canonical argument prefix as the
  plan key. Trim a trailing argument only if every variant treats it
  like omission. For example, `matmul::<_>` has its own plan when the
  first size has a default. A function reference and a direct call
  share that plan. Host instructions use the key to load the checked
  object. The module's bounded JIT cache uses the same key together
  with device, dtype, extents, alignment and, for physical grids, flags
  and strides. Eviction may lead to new measurements. CPU and CANN use the
  first matching tuple. Fully fixed calls bypass timing everywhere. Standalone
  Wasm and native functions retain the existing tensor boundary rules.
- `goo tile` reports declared defaults, the first matching configuration
  and any additional matches without profiling. `--const NAME=SIZE` fixes
  a size and `--const NAME=_` requests automatic selection. Alternatively,
  `--kernel` accepts an exact plan key already present in the package,
  including the canonical argument prefix. That key selects a checked
  specialization and cannot be combined with `--const`. Set runtime
  dimensions separately with `--dim`. The symbolic `--emit schedule`
  view lists each matching configuration in order. It reports no
  timing winner.

## Alternatives and costs

Separate functions for each shape duplicate the kernel and place device
policy at every call. Automatic search for every kernel adds unpredictable
first-call costs. A finite list makes those costs visible. Tuning still
spends device memory on reference outputs and synchronizes the current
stream during measurement. A fixed call is useful for reproducible launches,
graph warmup and short jobs.

## Compatibility

Fully defaulted kernels with a `tune` list now use those defaults on
ordinary calls. Use `_` on a Goo call to request selection, or omit a
declaration default and list the complete choices to make ordinary
calls automatic. Python signatures stay unchanged. General
constant generics and dynamic tensor dimensions in type signatures remain
separate designs.

## Verification

Check the guide, invalid values, target overrides, lexical aliases, fixed
calls and inspection. Compare matrix products on partial tiles to PyTorch.
Observe compilation and reuse for repeated and changed shapes on CUDA.
Check the CPU path without requiring a CUDA driver.

## Open questions

Possible follow-ups include persisted measurements and support for timing
on additional accelerators. Neither is required for per-module selection.

## Decision and evidence

An earlier implementation started profiling whenever a kernel declared
`tune`. In review the maintainer pointed out that this made ordinary
calls ignore their declared defaults. The revised rule makes defaults
predictable and lets authors reserve automatic selection for open sizes.

The [matrix example](../examples/transformer_kernels/src/matrix.goo)
uses the same body for both schedules. When tuning on an RTX 3080 Ti, a local FP16
run chose 32 rows for a 32×4096 by 4096×4096 product and 64 rows for
square products of order 2048 and 4096. These choices describe one
measurement. The implementation contains no device-specific size table.

The [compiler cases](../tests/cli/tilelang_parameters.rs) cover imports,
target defaults, invalid schedules and reuse of equivalent specializations.
The [execution tests](../tests/fixtures/check_tile_parameters.py) exercise
real kernels on CPU and CUDA with controlled timings. They also check
that a failed comparison leaves no cached winner. The
[IR checks](../tests/cli/tilelang_blocks.rs) inspect the grid, accumulator
and copy offsets after a fixed choice.
