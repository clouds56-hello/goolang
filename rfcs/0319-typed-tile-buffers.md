# RFC 0319 · Typed tile buffers and intrinsic effects

**Status** Implemented
**Opened** 2026-12-30
**Related work** [Row kernels](0313-tilelang-kernels.md), [physical grids](0314-block-kernels.md), [tile parameters](0316-tile-parameters.md), [pipeline bounds](0317-pipeline-bounds.md)

## Problem

The source call `tile::gemm(lhs, rhs, acc)` looks like it writes `acc`.
It also reads the previous sum. Omitting `tile::clear(acc)` leaves that
first read undefined. A reader should be able to see this dependency
in the checked program, before compiling for a particular GPU.

## Guide

Save this kernel as `row_sums.goo`. It produces one FP32 sum per row.

```rust
#[kernel(tile)]
pub fn row_sums(x: Tensor) -> Tensor {
  let (m, n) = x.shape;
  let out = tile::empty::<f32>([m]);
  with row = tile::kernel(m) {
    let values = tile::alloc_fragment::<f32>([n]);
    tile::copy(x[row, ..], values);
    out[row] = tile::reduce_sum(values);
  }
  out
}
```

Run `goo tile row_sums.goo --emit schedule`. The device listing includes
the following lines.

```text
  x: Buffer<dtype, [m, n], Input>
  out: Buffer<f32, [m], Output>
  values: Buffer<f32, [n], Fragment>
  call tile::copy(read x[row, ..], write values)
  %0: f32 = call tile::reduce_sum(read values)
  store %0 -> out[row]
```

Removing the copy produces ``fill `values` before reading it`` at the
argument to `tile::reduce_sum`. Restore the copy to initialize all `n`
elements. The source still uses `Tensor` and ordinary Goo expressions.
`Buffer` is how the inspector displays a checked device buffer.

## Rules

### Source and checked program

A tile declaration keeps its expanded AST. HIR attaches the declared
axis names, scalar types, logical buffer types and direct memory
effects to their original expressions. A store records the write on
its target. Each load within the value expression records its own read.
Effects of a call follow the order of its buffer operands.

Each launch has a table of buffers. A buffer records its name,
element type (`dtype` supplied by input storage or explicit `f32`),
ordered extents and space (`Input`, `Output`, `Shared` or `Fragment`).
Rows use the logical last-axis view. Physical kernels use the bound
tensor axes. Scalar arithmetic, control flow, indexing and loop nests
retain their checked order.

For example, the [matrix kernel](../examples/transformer_kernels/src/matrix.goo)
has `Buffer<f32, [BM, BN], Fragment>` in HIR. Its default launch has
`[32, 64]` and the second candidate for `matmul::<_>` has `[64, 64]`.
Both retain the physical output shape `[m, n]`.

### Intrinsic contracts

| Call | Reads | Writes |
| --- | --- | --- |
| `copy(src, dst)` | Source region | Destination region |
| `clear(dst)` or `fill(dst, value)` | Any loads in the scalar expression | Destination |
| `gemm(lhs, rhs, acc)` | Left tile, right tile and accumulator | Accumulator |
| Physical reduction | Matrix fragment | Vector fragment on the remaining axis |
| Row reduction | One initialized scratch row | Returns a scalar `f32` |

Check all incoming reads before making a write visible. Inputs are
read-only, outputs are write-only, and an output needs one complete
write. A complete parallel store initializes scratch after checking
its indices and value. A write inside a possibly empty clipped
pipeline cannot establish initialization after that pipeline.

Apply the shape, element, storage and coverage rules of RFCs 0313
and 0314 to every implementation and each permitted specialization.
A failed operand check points at the use. A failure specific to a
candidate identifies the tuple and retains the underlying diagnostic.

### Launch and backend

1. Goo checks the authored program and constants, including dependencies,
  logical extents, grid partitions and any applicable target restrictions.
  Physical launches already require a scratch element count within
  the signed 32-bit index range. During checking, count symbolic
  extents as one to reject provably oversized allocations at the
  offending buffer. When inspecting a target, check the actual extents
  of each selected candidate, including CUDA padding. CUDA previews
  also check GEMM tile multiples and the 65535-block limit on grid axes
  y and z. A generic fallback can remain valid on CPU.
  The browser, `goo hir` and `goo tile --emit schedule` need no device.
2. At launch Goo validates actual tensors. For `a[m, k]` and `b[k, n]`,
  the second occurrence of `k` constrains `b.shape[0]`. Check rank,
  dimensions, dtype, device and supported strides before compiling for
  a new input layout. Preserve these distinctions in cache selection.
3. The host adapter constructs a TileLang `PrimFunc` from the checked
  operations, applying the target's existing padding and masking rules.
  TileLang lowers those operations to device layouts and instructions.
  Passing Goo's checks cannot guarantee backend support, resource fit,
  numerical equivalence between variants or performance.

## Alternatives and costs

Deferring every error to the backend makes diagnostics depend on an
installed toolchain. Reproducing hardware scheduling in Goo would
couple the language to backend implementation choices. Keeping the
logical program lets both the checker and inspector use the same
contracts. A new intrinsic still needs a checker rule, lowering and
tests. The extra metadata increases the size of a launch plan.

## Compatibility

Goo syntax and the Python and native calling conventions stay the same.
The development JSON format changes. Read `implementation.buffers`
by name. A buffer intrinsic uses `op: "call"`, a qualified `intrinsic`
and ordered `args` with `name`, `offsets` and `access`. The access modes
are `read`, `write` and `read_write`. A whole buffer has no offsets.
Within an indexed region `null` denotes a full axis. Options such as
`transpose_b` and `dim` remain on the call. HIR omits empty `effects`.
No new Wasm execution target is introduced.

## Verification

Run `cargo test --locked --test cli tilelang::`. Compare checked types
and effects for matrix products, attention and row reductions. Reject
an uninitialized accumulator, a wrong reduction shape, a second output
write and a bad tuning tuple. Use the [backend checks](../docs/compiler.md#check-the-tilelang-backend)
to compare CPU and CUDA output with PyTorch.

## Open questions

Future operations with partial writes or asynchronous completion may
need finer initialization rules. The current contracts cover complete
synchronous operations in the supported kernel subset.

## Decision and evidence

The design discussion favored checking the authored operations while
leaving device scheduling to TileLang. The [IR types](../src/ir/tile.rs)
and [contracts](../src/tilelang/intrinsics.rs) are shared by both views.
[Compiler tests](../tests/cli/tilelang_types.rs) check source spans and
operation order. [Browser tests](../site/tests/browser.ts) follow a
buffer within a candidate and navigate from a GEMM call to its source.
