# RFC 0314 · Multidimensional TileLang kernels

**Status** Implemented
**Opened** 2026-12-29
**Related work** [Explicit kernel schedules](0313-tilelang-kernels.md), [kernel gradients](0146-kernel-gradients.md), [tensor indexing](../docs/python.md)

## Problem

Multiplying two matrices needs a grid over the output and a loop over
the inner dimension. Attention needs two such products interleaved with
masking and reductions. Flattening all leading dimensions into a row
number hides which batch and head should supply the keys. Saving the
entire score matrix for backward also makes memory grow quadratically
with sequence length.

## Guide

Save this as `matrix_product.goo`. Each block computes a 32×64 part of
the result. The last block has one valid row and 51 valid columns.

```rust
use python::torch;
use python::torch::Tensor;

#[kernel(tile)]
pub fn matmul(a: Tensor, b: Tensor) -> Tensor {
  let (m, k) = a.shape;
  let (k, n) = b.shape;
  let bm = 32;
  let bn = 64;
  let bk = 32;
  let out = tile::empty([m, n]);
  with grid = tile::kernel(tile::ceildiv(n, bn), tile::ceildiv(m, bm), threads: 64) {
    let (bx, by) = grid;
    let lhs = tile::alloc_shared([bm, bk]);
    let rhs = tile::alloc_shared([bk, bn]);
    let acc = tile::alloc_fragment::<f32>([bm, bn]);
    tile::clear(acc);
    for p in tile::pipelined(tile::ceildiv(k, bk), stages: 2) {
      tile::copy(a[by * bm, p * bk], lhs);
      tile::copy(b[p * bk, bx * bn], rhs);
      tile::gemm(lhs, rhs, acc);
    }
    tile::copy(acc, out[by * bm, bx * bn]);
  }
  out
}

fn main() {
  let a = torch::ones([33, 39])$Tensor;
  let b = torch::ones([39, 51])$Tensor;
  let result = matmul(a, b);
  torch::testing.assert_close(result, torch::full([33, 51], 39.0));
  println("33 by 51, every value is 39");
}
```

With the [TileLang dependencies](../docs/tilelang.md#try-it),
`goo run matrix_product.goo` prints
`33 by 51, every value is 39`. Without the dependencies,
`goo tile matrix_product.goo --dim m=33 --dim k=39 --dim n=51`
shows the checked grid and operations.

Writing `a[by * bm, p]` advances the origin by one element on each
iteration. Goo rejects that stride. Use `p * bk` to advance one
whole tile. `tile::copy` handles the remaining seven elements in
the second inner tile.

The [transformer package](../examples/transformer_kernels) gives
runnable examples of row and column reductions, boolean masks, FP32
side outputs and explicit backward kernels. It links the upstream
DeepSeek, TileLang and FlashAttention implementations.

When the next operation merges attention heads, choose their storage
order at allocation time. Given `q.shape` bound to `(batch, heads, m, dim)`,
use `tile::empty_like(q, order: [batch, m, heads, dim])`. Copy to
`out[b, h, bq * BM, 0]` just as before. The caller can now transpose
the middle axes and flatten the heads without copying the data.

## Rules

### Views, parameters and results

- Retain the `#[kernel(tile)]` declaration, target selection and host
  types from [RFC 0313](0313-tilelang-kernels.md). A launch with
  multiple axes, a `tile::ceildiv` partition or a `tile::reverse`
  extent uses physical axes.
  Multiple shape bindings, a tuple rank other than two, or explicit
  `tile::shape(tensor)` also select the physical view. A single
  `let (m, n) = x.shape;` on a plain one-axis grid preserves the
  flattened row convention. A kernel uses one view throughout.
- Before launching, bind each physical input once with one to four
  dimension names. `let (tokens, n, n) = logits.shape;` requires
  square matrices. The same dimension name on multiple inputs also
  requires equality. These declarations introduce dimension constraints
  only within the kernel. Bind positive integer constants here for
  tile sizes, loop counts and pipeline depth. To specialize those sizes
  at a call or compare schedules on CUDA, declare
  [tile parameters](0316-tile-parameters.md) on the function.
- Ordinary inputs share their device and storage dtype, one of FP16,
  BF16 and FP32. `tile::shape::<f32>(stats)` requires an FP32 tensor
  on that device. At least one ordinary input supplies the storage
  dtype. Require positive dimensions. In addition to contiguous
  inputs, allow read-only views with positive strides and unit stride
  on the last axis. The element count, strides and storage span from
  the first to last addressed element must fit signed 32-bit indices.
  Outputs are contiguous by default.
- Accept `float` scalar arguments passed at launch as FP32 and `bool`
  flags specialized at compilation. Boolean flags distinguish cached
  kernels. Scalar values can change on successive calls.
- Allocate one or two fresh outputs before the launch. Use
  `tile::empty_like(input)` to keep the input's shape and dtype, or
  `tile::empty([m, n])` with one to four bound dimensions and optional
  `::<f32>` storage. Return each output once as `Tensor` or
  `(Tensor, Tensor)`. Variants must agree on parameter names and types,
  visibility, input and output axis names, storage and result order.
- Both output constructors accept an optional `order` on physical grids.
  List the logical axis names once each, slowest varying first. An
  explicit order requires distinct axis names and the last axis must
  stay last. For example, `order: [batch, heads, dim, m]` is invalid
  for `[batch, heads, m, dim]`. Omit the argument for repeated axes.
  Normalize an identity order to the default. Variants must agree on
  the normalized order.
- Allocate one dense buffer in the requested order. A logical axis at
  storage position `i` has stride equal to the product of the extents
  after `i`. Logical indexing, shape, result dtype, coverage and the
  element count stay the same. No arbitrary strides or aliases to input
  storage are introduced.

### Launch, transfers and computation

The [intrinsic contracts](0319-typed-tile-buffers.md) record these
accesses in HIR and the device program. For example, the accumulator
in `tile::gemm` is both read and written.

- `tile::kernel` takes one to three positive grid extents. Each is
  a dimension or `tile::ceildiv(dimension, size)` with a constant
  size. A single index binds directly. For more axes destructure the
  grid as the first statement. CUDA's optional `threads` follows
  RFC 0313. [RFC 0317](0317-pipeline-bounds.md) permits reversing a
  grid extent without changing its partition.
- Allocate one- or two-dimensional scratch at the beginning of the
  launch using `tile::alloc_shared` or `tile::alloc_fragment` with
  a list of constants or full named dimensions. Storage defaults to
  the ordinary input dtype. `::<f32>` requests FP32.
- Initialize whole scratch buffers before reads by copy, clear, fill,
  reduction or a complete parallel store. `tile::clear(buf)` writes
  zero. `tile::fill(buf, value)` broadcasts a numeric scalar.
- `tile::copy` transfers between two equal scratch shapes or one
  scratch buffer and a global tensor origin. One index is required
  per global axis. A leading index selects one grid or pipeline
  position. Each remaining axis uses `index * size` with the exact
  partition and scratch extent, a single index for step one, or
  zero for a whole named extent. Partial loads read zero past the
  edge. Partial stores discard those lanes. Mask padded scores before
  reductions if zero is the wrong identity.
- A leading input axis can use `tile::group(h, kv_heads)`. The first
  argument is a unit-step grid index over a dimension such as `heads`.
  The second names the physical axis at this origin. Require `heads`
  to be a multiple of `kv_heads`. With four queries and two KV heads
  the reads visit heads `0, 0, 1, 1`. Lower this to
  `floor_div(h, floor_div(heads, kv_heads))` using the checked
  dimensions before any padding. Record the relationship in the
  layout so every implementation has the same input contract. Check
  it during target inspection and on the first call for that layout.
  This operation can share K/V storage without repeating it.
  Reject a grouped destination, a pipeline or tiled index, a
  trailing axis or an unrelated dimension. For example,
  `tile::copy(buf, out[b, tile::group(h, kv_heads), 0])` could
  have multiple writers and is invalid.
- Global inputs are read-only and global outputs are write-only.
  Each output has one copy outside loops. Its origin uses every
  grid index exactly once. This prevents overlapping writes and
  incomplete coverage. A pipeline may revisit scratch during its
  iterations.
- `tile::pipelined(count, stages: 2)` iterates a dimension or a
  ceiling division. The constant depth is 1 through 4, default 1.
  `tile::serial(count)` performs a positive constant number of
  iterations. Both loops live at launch scope and can contain
  parallel loops. A full traversal is nonempty. [Per-block pipeline
  bounds](0317-pipeline-bounds.md) can narrow it to an empty interval.
- `tile::parallel` takes one or two scratch extents. Read a matrix
  with the loop indices in order. A vector may broadcast along either
  matching index. Each store must use all parallel indices in order.
  Loop indices and immutable scalar bindings stay in their scope.
  Expressions include arithmetic, numeric comparisons, boolean
  operators, numeric `if` expressions, the row math methods, `exp2`,
  `tile::min`, `tile::max` and `tile::infinity()`. [RFC 0317](0317-pipeline-bounds.md)
  defines integer ceiling and floor division and index expressions.
- `tile::gemm(a, b, acc)` accumulates a matrix product. The optional
  literal `transpose_b: true` reads `b` as `[n, k]`. Both inputs use
  storage precision. The right operand is shared. The accumulator is
  an initialized FP32 fragment. Check all three shapes. On CUDA the
  chosen row policy requires a multiple of 16 rows per warp, columns
  divisible by 8 and an inner size divisible by 16.
- `tile::reduce_sum(x, y, dim: 1)` and `tile::reduce_max` overwrite
  a vector with the reduction of a matrix. Both are FP32 fragments.
  Axis 1 keeps the rows and axis 0 keeps the columns.

### Execution and inspection

The [block checker](../src/tilelang/blocks.rs) records an ordered
program. A [Goo adapter](../src/tilelang/block_launch.goo) specializes
the shapes and flags and [builds TileLang IR](../src/tilelang/blocks.goo).
CUDA maps the grid, pipelined loops, parallel loops, copies, matrix
products and reductions to native TileLang operations. Full named
scratch extents can grow to satisfy GEMM alignment and power-of-two
reductions. Guard logical lanes with the correct identity. Global
shapes and strides stay unchanged. Bind noncontiguous inputs with
`T.StridedTensor` and specialize the cache key on their strides.
Include every input shape so a later mismatch between shared axes
cannot hit a validated entry. Recheck device, dtype, gradient state
and pointer alignment at launch. CUDA can use vector transfers for
packed views whose row starts stay aligned. Use scalar copies when
a sliced view offsets its address or breaks row alignment.
A CUDA TF32 matrix product can require a different lane assignment
from an FP32 result fragment. Stage the left fragment through shared
memory for that product. Storage rounding, TF32 products and reduction
order can change numerical results.

For an ordered output, the adapter binds a `T.view` with the logical
shape and strides over the packed allocation. It applies the same
permutation to the resulting PyTorch tensor. The plan records the
storage position of each logical axis in `permute`. For example,
`[b, h, m, d]` stored as `[h, m, b, d]` gives `[2, 0, 1, 3]`.

The CPU C target uses serial loops and guarded loads and stores.
It reuses a per-call workspace for large scratch allocations.
The experimental Ascend path linearizes the grid onto a single
core index and uses serial arithmetic. Compilation or device errors
propagate. The compiler never transfers tensors between devices.

Use `goo tile --dim NAME=SIZE` and `--flag NAME` repeatedly for
inspection. First occurrences in the final two input axes default
to 64, others to 1. Preview assumes contiguous, aligned tensors.
Flags default to false. Reject duplicate and
unknown settings and row options on physical grids. Inspection uses
the same program and never runs the host.

As with row kernels, the CPython module, native executable and
extension use PyTorch. A standalone Wasm target cannot call them.
Raw kernels reject gradient recording on tracked inputs and forward
tangents. A [Goo autograd function](../examples/transformer_kernels/src/autograd.goo)
can pair the explicit programs and save only the inputs, result and
row statistics for first-order gradients.

## Alternatives and costs

Calling PyTorch's attention directly remains simpler when its layout
and schedule fit. It gives the Goo author no control over the score
tiles. General device indexing would express more kernels, but would
need checks for aliasing, synchronization and uninitialized lanes.
Whole-buffer copies and matched axes keep those checks local.

The two backward sweeps repeat work in exchange for unique output
writers and no score matrix in global memory. The author must choose
tile sizes and resource use. The backend can still reject a schedule
for layout or hardware limits.

## Compatibility

Existing one-axis row programs keep their logical shapes and
`--rows` and `--width` previews. Block programs use the same
package compilation and device override rules. No standalone ABI
or general Goo indexing rule changes.

## Verification

The [CLI tests](../tests/cli/tilelang_blocks.rs) accept matrix products
in both orientations and inspect the two products in the attention
loop. They reject bad origins, uninitialized reads, incompatible
products, conflicting writes, invalid reductions and mismatched
overrides. The [tensor tests](../tests/fixtures/check_transformer_kernels.py)
compare against independent PyTorch expressions for tails, mixed
output precision, rectangular masks and gradients. They check the
pointer and strides of a sliced input at the kernel call and follow
the derivatives through a packed QKV projection. Tests alternate
aligned and misaligned views of the same shape and pitch, and
check that a warm cache still rejects incompatible inputs.

```sh
cargo test --locked --test cli tilelang::
GOO_TEST_NATIVE=1 cargo test --locked --test cli tilelang:: -- --include-ignored
GOO_TEST_NATIVE=1 GOO_DEVICE=cuda cargo test --locked --test cli tilelang:: -- --include-ignored
```

## Open questions

Which schedules need different tile shapes or layouts on real B200
and Ascend hardware?

## Decision and evidence

Extend the explicit launch model with named physical axes and
whole-buffer operations. This keeps the online softmax, rescaling
and two backward sweeps in Goo and exposes their schedule to
inspection. The examples ran on CPU and an RTX 3080 Ti with
TileLang 0.1.16. BF16 CUDA for the matrix and attention products
cross-compiled for B200. AscendC source generation was checked.
Execution on those two machines remains unverified.

The December 31 revision adds dense output order. The projection
after attention needs adjacent heads. Keeping the logical indexing
independent of storage removes a copy and still lets the checker
prove each element has one writer. A [three-axis permutation](../tests/fixtures/check_tile_bounds.py)
checks the direction of the mapping. The [Byte LM measurements](../examples/transformer_kernels/README.md#byte-lm-measurements)
show the effect on peak memory.

Grouped origins extend the same read contract. The [attention
example](../examples/transformer_kernels/src/flash.goo) reads the
original K and V tensors directly. The [gradient check](../tests/fixtures/check_transformer_kernels.py)
verifies saved storage and compares four query heads sharing one or
two KV heads with PyTorch. The extra reduction in
backward trades temporary per-query contributions for independent
writers. The host adapter and native extension share this lowering.
