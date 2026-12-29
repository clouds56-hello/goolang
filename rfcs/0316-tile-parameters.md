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

Expect `True`. On CPU this compares blocks of 64 and 128 elements.
With `torch::randn(513, device: "cuda")` the first call measures both
and caches the winner. Write `#[kernel(tile)]`
to keep every ordinary call on the declared default. A call such as
`duplicate::<0>(x)` fails during checking. Use a positive literal even
when a particular input has fewer elements than a whole block.

## Rules

- A tile function can declare an ordered list of `const NAME: i32 = N`
  parameters. Names must be distinct from each other and value parameters.
  Defaults, explicit arguments and candidates are positive integer literals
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
- Explicit `::<N, ...>` arguments bind a prefix in declaration order and
  fill the rest from each implementation's defaults. This fixes the
  schedule even when all arguments equal the defaults. Use the ordinary
  lexical lookup and call rules. The specialized function takes the same
  value arguments. Constants add no host or device arguments.
- `tune` lists additional complete tuples in declaration order. Check the
  default and every candidate even on machines without a GPU. Require
  distinct configurations and at most 32 including the default. Report
  invalid schedules at compile time. When checking CUDA tuning choices,
  a CUDA-specific implementation or a pinned CUDA preview, check fixed
  GEMM sizes against the warp count and axis alignment. A generic fixed
  call can run on CPU, so the actual backend checks any remaining
  hardware requirements. No Cartesian product is implicit.
- A tuning declaration promises equivalent results for every valid input.
  On a CUDA cache miss outside graph capture, compile the schedules and
  compare every candidate's outputs with the default on that input using
  PyTorch's dtype tolerances and matching NaNs. This check can detect a
  mistake, though it cannot prove equivalence on later inputs. Time warmed
  calls with CUDA events on the current stream. Choose the lowest median
  time, retaining declaration order on ties. Surface errors and cache a
  winner only after validation and timing succeed.
- Reuse the module's bounded specialization cache including the plan,
  device, dtype, extents, alignment and, for physical grids, flags and
  strides. Eviction may lead to new measurements. CPU and CANN use the
  selected defaults. Explicit choices bypass timing everywhere. Standalone
  Wasm and native functions retain the existing tensor boundary rules.
- `goo tile` shows the selected defaults and candidate schedules without
  profiling. `--const NAME=SIZE` fixes a value for inspection, separately
  from runtime input dimensions supplied with `--dim`.

## Alternatives and costs

Separate functions for each shape duplicate the kernel and place device
policy at every call. Automatic search for every kernel adds unpredictable
first-call costs. A finite list makes those costs visible. Tuning still
spends device memory on reference outputs and synchronizes the current
stream during measurement. A fixed call is useful for reproducible launches,
graph warmup and short jobs.

## Compatibility

Existing tile declarations, calls and Python signatures keep their meaning.
This extends expression specialization only for tile functions. General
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

The local discussion favored explicit constants for experiments and
shape-dependent selection for repeated calls. Retain fixed execution by
default and make the extra first-call work opt-in.

The [matrix example](../examples/transformer_kernels/src/matrix.goo)
uses the same body for both schedules. On an RTX 3080 Ti, a local FP16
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
