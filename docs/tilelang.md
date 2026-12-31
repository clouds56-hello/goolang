# Write a TileLang kernel in Goo

In a `#[kernel(tile)]` function you choose the launch grid, storage,
parallel loops and reductions. On the first call for a shape and target,
a [Goo adapter](../src/tilelang/runtime.goo) builds a
[TileLang primitive function](https://tilelang.com/autoapi/tilelang/language/eager/builder/index.html)
and hands it to the [TileLang compiler](https://www.tilelang.com/autoapi/tilelang/jit/index.html).
The host passes ordinary PyTorch tensors.

Start with [one row per block](#write-the-parallel-loops) for RMSNorm
or [a grid of matrix tiles](#tile-a-matrix-product) for a pipelined
product. The [transformer examples](../examples/transformer_kernels)
include explicit FlashAttention forward and backward passes.
The [mixed classifier](../examples/mixed_pipeline) places a TileLang
kernel beside native and Wasm functions in a single Python module.

## Try it

From a checkout with [Goo on PATH](../README.md#try-it), run either
command without installing Python, a GPU toolkit or TileLang.

```sh
goo build examples/tile_ops
goo tile examples/tile_ops --kernel rms_norm --device b200
```

The first writes `examples/tile_ops/build/tile_ops.pyc`. The second
prints the selected operations, including `"selected": "b200"` and
`"threads": 256`. The file contains all variants. Previewing a device
has no effect on the file.

To run the [example](../examples/tile_ops/src/main.goo), use an
environment with PyTorch and a C++ compiler. Install the tested TileLang
version in that environment. The CPU path works without a GPU.

```sh
python3 -m pip install 'tilelang==0.1.16'
export GOO_PYTHON="$(command -v python3)"
goo run examples/tile_ops
```

Goo defaults to CPython 3.14. Match the interpreter with
`--python-version 3.13` or `--python-version 3.12` where appropriate,
both when producing bytecode and when running it.

The example picks CUDA if PyTorch reports it available. A CUDA run
requires a compatible NVIDIA driver, CUDA toolkit and PyTorch build.
To choose the tensors the example creates, set `GOO_DEVICE`.

```sh
GOO_DEVICE=cpu goo run examples/tile_ops
GOO_DEVICE=cuda goo run examples/tile_ops
```

Expect `RMSNorm and softmax matched PyTorch on cpu` or the corresponding
device name. TileLang may also log compilation. `GOO_DEVICE` belongs to
the example. A library always dispatches on the tensors it receives.

Run `goo test examples/tile_ops` for a CPU check with large,
equal inputs. Subtracting the maximum keeps softmax finite and each
output should be `1 / 37`.

## Write the parallel loops

The [RMSNorm kernel](../examples/tile_ops/src/norm.goo) runs one CUDA
block per row. The first loop fills a fragment with squared values.
Once the reduction has produced a scale for the row, the second loop
writes the result. Both loops run in the same launch.

```rust
#[kernel(tile)]
pub fn rms_norm(x: Tensor, weight: Tensor, eps: float) -> Tensor {
  let (m, n) = x.shape;
  let out = tile::empty_like(x);
  with row = tile::kernel(m, threads: 128) {
    let squares = tile::alloc_fragment::<f32>([n]);
    for j in tile::parallel(n) {
      squares[j] = x[row, j] * x[row, j];
    }
    let scale = (tile::reduce_sum(squares) / n + eps).rsqrt();
    for j in tile::parallel(n) {
      out[row, j] = x[row, j] * scale * weight[j];
    }
  }
  out
}
```

For an input of shape `[2, 7, 37]` the kernel sees `m = 14` rows of
`n = 37` elements. The host gets back a tensor of shape `[2, 7, 37]`.
The row view uses the original storage. Only the kernel body uses this
two-dimensional interpretation of `x.shape`.

| Goo inside the kernel | Meaning on CUDA |
| --- | --- |
| `with row = tile::kernel(m, threads: 128)` | Launch `m` blocks with 128 threads each. Bind the block index to `row`. |
| `tile::alloc_fragment::<f32>([n])` | Allocate `n` float32 elements distributed across the block’s threads. |
| `tile::alloc_shared::<f32>([n])` | Allocate a float32 row in block-shared memory. |
| `for j in tile::parallel(n)` | Distribute all `n` columns across the block. A thread can process several columns. |
| `tile::copy(x[row, ..], values)` | Copy the current row into `values`. |
| `tile::reduce_sum(squares)` | Sum the completed buffer and return a float32 scalar. |

Use `tile::reduce_mean`, `tile::reduce_min` and `tile::reduce_max` for
the other reductions. A NaN in the row propagates through min and max.
Scalar expressions support numeric literals, unary minus, `+`, `-`, `*`,
`/` and the methods `abs`, `sqrt`, `rsqrt`, `exp`, `log` and `tanh`.

The compiler checks each address. In this example `x[row, j]` reads a
matrix, `weight[j]` reads a vector shared across rows, and `squares[j]`
accesses the current column of temporary storage. A read of `squares[j]`
before its first write or an access like `weight[j + 1]` fails at compile
time. Inputs are read-only. Write each output element once. A fragment
can be reused. [Softmax](../examples/tile_ops/src/softmax.goo) overwrites
its scores with exponentials after computing the maximum.

## Choose the output shape

Use `tile::empty_like(x)` to produce a tensor with the same shape and
dtype as `x`. For one float32 value per row, use `tile::empty::<f32>([m])`
and store into `out[row]` outside the parallel loop.

```rust
#[kernel(tile)]
pub fn energy(x: Tensor) -> Tensor {
  let (m, n) = x.shape;
  let out = tile::empty::<f32>([m]);
  with row = tile::kernel(m) {
    let a = tile::alloc_fragment::<f32>([n]);
    for j in tile::parallel(n) {
      let v = x[row, j];
      a[j] = v * v;
    }
    out[row] = tile::reduce_sum(a);
  }
  out
}
```

With an input of shape `[2, 7, 37]`, `energy` returns a float32 tensor
of shape `[2, 7]`. A one-dimensional input gives a rank-zero tensor.

In the row view, matrix inputs share a shape. A vector must have exactly
`n` elements. Use contiguous tensors on one device with one dtype,
`float32`, `float16` or `bfloat16`. Arithmetic and reductions use float32.
The `float` argument `eps` is a runtime scalar. Changing it reuses the
compiled kernel.

## Tile a matrix product

In the [matrix example](../examples/transformer_kernels/src/matrix.goo),
the grid covers the output. Each block loads pairs of input tiles and
accumulates their products. Try `goo run examples/transformer_kernels`
to check the result for a 33×39 matrix and a 39×51 matrix.

```rust
#[kernel(tile, tune: [(64, 64, 32)])]
pub fn matmul<
  const BM: i32 = 32,
  const BN: i32 = 64,
  const BK: i32 = 32,
>(a: Tensor, b: Tensor) -> Tensor {
  let (m, k) = a.shape;
  let (k, n) = b.shape;
  let out = tile::empty([m, n]);
  with grid = tile::kernel(tile::ceildiv(n, BN), tile::ceildiv(m, BM), threads: 64) {
    let (bx, by) = grid;
    let lhs = tile::alloc_shared([BM, BK]);
    let rhs = tile::alloc_shared([BK, BN]);
    let acc = tile::alloc_fragment::<f32>([BM, BN]);
    tile::clear(acc);
    for p in tile::pipelined(tile::ceildiv(k, BK), stages: 2) {
      tile::copy(a[by * BM, p * BK], lhs);
      tile::copy(b[p * BK, bx * BN], rhs);
      tile::gemm(lhs, rhs, acc);
    }
    tile::copy(acc, out[by * BM, bx * BN]);
  }
  out
}
```

Here `a.shape` and `b.shape` name physical axes. The shared name `k`
requires equal inner sizes. A plain `tile::kernel(m)` with one
two-axis `.shape` still uses the row view. Multiple grid axes, a `tile::ceildiv` partition
or a `tile::reverse` extent select physical shapes. Multiple shape
bindings, other ranks and explicit `tile::shape(a)` do too.

1. Bind each input's one to four axes and allocate one or two outputs.
  Use `tile::shape::<f32>(x)` for an FP32 side input such as the
  log-sum-exp, and `tile::empty::<f32>([m])` for an FP32 output.
2. Each grid axis is a dimension or a partition of one. Bind the
  indices in launch order. Here `bx` picks output columns and `by`
  picks rows. `p` sweeps the inner dimension in steps of `BK`.
3. `tile::copy` takes the origin in global memory and the whole
  scratch buffer. The last tile loads zeros past an edge and stores
  only valid elements. Use origin `0` to cover a full named axis.
4. `tile::gemm` adds to the accumulator. Clear it before the loop.
  Use `transpose_b: true` for a right input stored as `[n, k]`.
  `stages: 2` requests a two-stage CUDA pipeline. CPU and Ascend
  execute the same operations in serial order.
5. Accelerator layouts impose shape limits. For CUDA choose a row
  tile divisible by 16 times the warp count, a column tile divisible
  by 8 and an inner tile divisible by 16. Named full axes can be
  padded within scratch. The physical tensors keep their original sizes.

[Addition](../examples/transformer_kernels/src/matrix.goo) uses
`for (i, j) in tile::parallel(size, size)` to update individual lanes.
[Sinkhorn](../examples/transformer_kernels/src/deepseek.goo) alternates
`tile::reduce_sum(mix, rows, dim: 1)` and
`tile::reduce_sum(mix, cols, dim: 0)` inside `tile::serial(9)`.
A vector can broadcast on either axis of a parallel loop.

### Choose an output storage order

A physical grid can write a dense tensor in the order its next consumer
needs. For a query with shape `[batch, heads, m, dim]`, use

```rust
let out = tile::empty_like(q, order: [batch, m, heads, dim]);
```

The kernel and the caller still index `out[b, h, i, j]`. Storage puts
all heads for one token next to each other. In a PyTorch projection,
`out.transpose(1, 2).flatten(2)` now returns a view.

Both `tile::empty` and `tile::empty_like` accept `order`. List every
dimension once and keep the last one in place. Omit `order` to get
a contiguous result or when two axes share a dimension name. The
schedule prints the chosen order and the JSON plan records the
storage position of each logical axis.

### Choose tile sizes

In `matmul`, `m`, `n` and `k` come from the input tensors. `BM`, `BN`
and `BK` set the size of each block before TileLang builds the kernel.
For example, an input with 33 rows needs two blocks of 32 rows or one
block of 64 rows. Both schedules write exactly 33 rows.

```rust
let standard = matmul(a, b);            // 32 × 64 × 32
let fixed = matmul::<64>(a, b);         // 64 × 64 × 32
let same = matmul::<64, 64, 32>(a, b); // Same fixed schedule
let tuned = matmul::<_>(a, b);          // Compare 32 and 64 rows on CUDA
```

**Omitting a size uses its declared default.** An ordinary call to this
matrix product always uses 32 rows, including when called from Python.
The `tune` list describes available choices. A fully specified schedule
never starts a timer.

Write positive integer literals in declaration order to fix sizes. An
explicit `_` asks Goo to choose that position. For example, `matmul::<_>`
leaves the row count open and keeps the column and inner sizes at 64
and 32. Constants can control block sizes, copy offsets, loop counts,
pipeline stages and launch thread counts. A row kernel can parameterize
`threads` while its width comes from the last axis of the input.

#### Automatic sizes

To let `matmul(a, b)` choose a row size, omit the default for `BM` and
list both complete tuples. Keep the same body.

```rust
#[kernel(tile, tune: [(32, 64, 32), (64, 64, 32)])]
pub fn matmul<
  const BM: i32,
  const BN: i32 = 64,
  const BK: i32 = 32,
>(a: Tensor, b: Tensor) -> Tensor {
```

- Goo selects the [target implementation](#override-a-target) first.
  Each implementation declares the same constant names in the same
  order and can supply its own defaults and choices.
- Each omitted size with no default is automatic. A complete set of
  defaults supplies the first choice implicitly. Include at most 32
  distinct choices in total. Each must compute the same result.
- Goo keeps tuples matching every fixed size. Zero matches give a
  compile-time error. One match runs directly. CPU and CANN use the
  first match. A fully fixed call can also specify a schedule outside
  the list.

For multiple matches on CUDA, Goo compiles each choice and compares
its outputs with the first match using `torch.testing.assert_close` with
matching NaNs. It times warmed calls with CUDA events on the current
stream. The lowest median wins. A failed check or launch propagates to
the caller. Checking the first input cannot prove equivalence for all
inputs.

Profiling can take seconds including compilation and synchronizes the
stream. The module caches the winner for that device, shape, dtype,
layout, alignment and flags. A new shape or an evicted entry can trigger
another measurement. Warm up the same input shape and layout before CUDA
graph capture.

Inspect the [example](../examples/transformer_kernels/src/matrix.goo)
with its declared defaults, an automatic block height and a fixed
override. These commands run without Python or a GPU.

```sh
goo tile examples/transformer_kernels --kernel matmul --dim m=33
goo tile examples/transformer_kernels --kernel matmul --dim m=33 --const BM=_
goo tile examples/transformer_kernels --kernel matmul --dim m=33 --const BM=64
```

`const_defaults` shows the declared sizes, with `null` for any missing
default. `implementation.constants` shows the first selected tuple.
Only the second command includes `implementation.candidates`. Inspection
never profiles. Use `--emit tir` or `--emit source` to lower the first
selected schedule.

### Stream a sequence

[FlashAttention](../examples/transformer_kernels/src/flash.goo)
launches one grid axis each for query tiles, heads and batches.
It streams key tiles, rescales the running softmax at each new
maximum and returns the output and row log-sum-exp. Mask the
out-of-bounds scores explicitly. A key filled with zeros still has
a finite dot product and would otherwise contribute to the softmax.

```sh
goo tile examples/transformer_kernels --kernel flash_fwd --dim m=47 --dim n=97 --dim dim=32 --flag causal --dtype float16 --emit tir
```

The first 32 queries need three key tiles and the last 15 need four.
Each iteration performs two matrix products. With `--flag causal` omitted,
both query blocks visit all four tiles.

#### Share key and value heads

In grouped-query attention, several adjacent query heads read the same
key and value head. Bind `q.shape` to `(batch, heads, m, dim)` and
`k.shape` to `(batch, kv_heads, n, dim)`. Use the query index `h` on a
grid of size `heads` and select a shared input with `tile::group`.

```rust
tile::copy(k[b, tile::group(h, kv_heads), bk * BN, 0], key);
```

For four query heads and two KV heads, queries 0 and 1 read head 0,
and queries 2 and 3 read head 1. The input keeps its two physical heads.
Goo checks the group size before compilation. Try changing `heads` to
3 in this command to see the divisibility error.

```sh
goo tile examples/transformer_kernels --kernel flash_fwd --dim heads=4 --dim kv_heads=2 --emit schedule
```

Use a unit-step grid index and the name of the leading input axis.
Grouping a write would let multiple blocks update the same output.
The [backward example](../examples/transformer_kernels/src/flash_backward.goo)
writes one contribution per query head and sums the contributions
belonging to each KV head.

#### Map the longest blocks first

In causal attention, later queries see more keys. Map the last query
tile to physical index zero with `tile::reverse(tile::ceildiv(m, BM))`.
For three query tiles, `bq` takes values 2, 1 and 0 at physical
indices 0, 1 and 2. Ordinary copies still start at `bq * BM`. A
partial final tile stays partial and every output keeps one writer.

`tile::reverse` accepts one grid dimension or partition. Blocks can
still execute concurrently in any order. The mapping leaves the
order of operations inside each block unchanged.

#### Bound a pipeline

Keep the full physical partition as the first argument. Use `start`
and `end` to visit a half-open interval of its tile indices. For example,
the forward pass stops after the tile containing the last visible key.

```rust
let keys = if causal { n - m + (bq + 1) * BM } else { n };
for bk in tile::pipelined(tile::ceildiv(n, BN), end: tile::ceildiv(keys, BN)) {
  tile::copy(k[b, tile::group(h, kv_heads), bk * BN, 0], key);
  // Compute the contributions from this tile.
}
```

The [backward pass](../examples/transformer_kernels/src/flash_backward.goo)
uses the same prefix for `flash_dq`. For `flash_dkv` it holds a key
block and skips earlier query blocks with `start: tile::floordiv(first, BM)`,
where `first` is `m - n + bk * BN` for causal attention. The first
visited index keeps its original value.

Bounds can depend on grid coordinates, dimensions, constant sizes and
integer expressions, including an `if` with two integer branches.
`tile::ceildiv` and `tile::floordiv` take a positive constant divisor.
Ordinary `/` produces a float. Omit either bound to reach that edge
of the partition. Goo clips the interval to the available tiles.
It may be empty, so initialize accumulators before the loop.

### Train with the attention kernels

The [Goo autograd function](../examples/transformer_kernels/src/autograd.goo)
pairs the raw kernels. Use it from another file in the example package
with gradient tracking enabled on the inputs.

```rust
use autograd::flash_attention;

let out = flash_attention(q, k, v, true);
out.backward(dy);
```

PyTorch supplies the context. The forward pass saves the three inputs,
output and log-sum-exp. The [backward helper](../examples/transformer_kernels/src/flash_backward.goo)
launches `flash_dq` to form the query gradient and the row dot products
of the output and its gradient. Then `flash_dkv` reuses those dot
products for the key and value gradients. The class returns all three
gradients and `None` for the causal flag. See the
[custom backward guide](python.md#write-a-custom-backward-pass) for
a scalar example and [Byte LM](../workloads/byte_lm/README.md#train-with-a-goo-attention-kernel)
for a training step with activation checkpointing or
[CUDA graph replay](../workloads/byte_lm/README.md#replay-a-full-cuda-update).

## Override a target

Give the override the same name, visibility and signature as the default
in the same file module. Its input and output shapes must agree with
the default. Its launch, buffers and operations can change independently.

The B200 implementation of RMSNorm keeps the input in a second fragment
for reuse across loops. This trades extra fragment storage for fewer
global reads in the source program. Its performance on B200 is unmeasured.

```rust
#[kernel(tile, device: "b200")]
pub fn rms_norm(x: Tensor, weight: Tensor, eps: float) -> Tensor {
  let (m, n) = x.shape;
  let out = tile::empty_like(x);
  with row = tile::kernel(m, threads: 256) {
    let values = tile::alloc_fragment::<f32>([n]);
    let squares = tile::alloc_fragment::<f32>([n]);
    tile::copy(x[row, ..], values);
    for j in tile::parallel(n) {
      squares[j] = values[j] * values[j];
    }
    let scale = (tile::reduce_sum(squares) / n + eps).rsqrt();
    for j in tile::parallel(n) {
      out[row, j] = values[j] * scale * weight[j];
    }
  }
  out
}
```

The [CANN implementation](../examples/tile_ops/src/norm.goo) uses
`#[kernel(tile, framework: "cann")]` and a mean followed by a square
root and division. It omits the CUDA thread count.

Call `rms_norm(x, weight, eps)` in that module. Elsewhere, use
`norm::rms_norm` or import it with `use norm::rms_norm;`. Implementations
belong to one file module. Declaration order has no effect. All bodies
are checked, even if their hardware is unavailable.

1. An exact `device` match wins. Recognized CUDA models are `a100`,
  `rtx_3080_ti`, `h100`, `h200`, `b100` and `b200`. Two devices with the
  same compute capability can have different implementations.
2. Otherwise a matching `framework` wins. The three entries below are
  also useful for previewing a generic target.
3. Otherwise Goo uses the required default body on that same backend.
  A compiler or driver failure propagates to the caller.

| Tensor device | Framework | TileLang target | Local verification |
| --- | --- | --- | --- |
| `cpu` | `cpu` | `c` | Compiled and executed |
| `cuda` | `cuda` | `cuda` | Executed on RTX 3080 Ti, cross-compiled CUDA for B200 |
| `npu` | `cann` | `ascend` | Generated AscendC source only |

The CANN path is experimental. Execution needs an Ascend device and
compatible CANN, PyTorch NPU and TileLang installations. B200 execution
also needs verification on that hardware.

CUDA uses 128 threads per block by default. Set `threads` in
`tile::kernel` to a power of two from 32 through 1024 in the default
or a CUDA implementation. In the default this setting affects CUDA
launches only. Goo masks
padding when the width is not a multiple of the thread count.
Test that your variants agree with a reference before measuring them.

## Inspect the generated code

The playground opens a tile example on **Kernel**. Choose a device
to see the checked operations for that implementation. Select a buffer
such as `acc` or a value such as `%3` to find its definition and uses
within one candidate. **Raw JSON** shows the exact plan. **HIR** shows
the authored body, symbolic types and buffer accesses. Select a row
there to highlight its source. **MIR**, **IR** and **Bytecode**
show the generated host launcher. Use **View kernel** to return to
the device operations.

Run the same checks locally without Python or a GPU.

```sh
goo tile examples/tile_ops --kernel rms_norm --device b200 --emit schedule
goo tile examples/transformer_kernels --kernel matmul --const BM=_ --emit schedule
goo tile examples/transformer_kernels --kernel 'flash_dq::<64, 64, 128, 2>' --emit schedule
```

The B200 schedule copies `x[row, ..]` to `values`, then reuses
that fragment in two parallel loops. The second command lists both
matrix schedules eligible for automatic selection. The third uses the
exact key of the wide dQ schedule called by `flash_bwd`. Copy this key
from the playground's kernel selector or `goo ir`. Use a plain name
with `--const` to try other sizes. Physical dimensions remain symbolic.
No timing takes place during inspection.

### Read a checked kernel

Follow `acc` in **Tiled matrix multiplication**. HIR shows
`Buffer<f32, [BM, BN], Fragment>` on the allocation. In the first
candidate, `BM` is 32 and `BN` is 64. The relevant lines in **Kernel**
are shown below.

```text
  acc: Buffer<f32, [32, 64], Fragment>
  call tile::clear(write acc)
    call tile::gemm(read lhs, read rhs, read/write acc)
  call tile::copy(read acc, write out[by * 32, bx * 64])
```

The GEMM inside the pipeline adds to the existing accumulator. Remove
`tile::clear(acc);` to see why that first write matters. Goo points at
the uninitialized `acc` in the GEMM call. Restore the clear before the
loop to keep the running sum across iterations.

`Buffer` is inspector notation. Its three parts give the element type,
logical shape and storage space. `dtype` takes the tensor storage type
at launch. `f32` always means FP32. The [checked IR](../rfcs/0319-typed-tile-buffers.md)
also records the read and write modes for each buffer argument.

### From checked operations to TileLang

The launcher loads a checked plan by name, such as `TilePlan @rms_norm`.
The host decodes the module's private plan data once at initialization.
The plan contains operations and buffer layouts. Goo never evaluates
kernel source text at runtime. A live call selects a variant from the
input device and compiles it for the input shape when needed.

Goo checks initialization, shapes and tile origins for each constant
configuration. A physical kernel whose scratch element count already
exceeds the 32-bit index range fails at the offending allocation. For
symbolic sizes, the preview checks each selected candidate with the
requested dimensions and target padding. A CUDA preview also checks
the GEMM tile multiples and the size of the grid.

At launch, Goo checks tensor ranks, shared dimensions,
dtypes, devices and strides. For example, if `a.shape` is `(4, 7)`
and `b.shape` is `(4, 7)`, `matmul(a, b)` reports that `b.shape[0]`
must be 7. TileLang handles the final mapping to hardware layouts and
instructions. A valid schedule can still exceed a device's resources.

### Optional CUDA launch helper

For repeated calls from a `.pyc` module, install the PyO3 runtime in the
same environment as PyTorch and restart the process.

```sh
python -m pip install ./python_runtime
```

The module binds the helper once at import. Goo still compiles and tunes
the first call for each layout. On a warm call the helper checks the new
tensors against that same cache, records their storage on the current
CUDA stream and passes the current scalar values to the kernel. A changed
shape, stride, storage dtype, alignment or compile-time flag can select
a different entry. No tensor identities or stream handles are cached.

Normal Goo dispatch handles other devices, tensor subclasses, forward-mode
AD, noncurrent CUDA devices and installations without the helper. The native
host uses that path too. The helper targets host overhead in eager calls.
CUDA graph replay already avoids those calls.

### Inspect generated code

To see the generated TileLang IR, use the Python environment above.

```sh
goo tile examples/tile_ops --kernel rms_norm --width 1024 --emit tir
goo tile examples/tile_ops --kernel rms_norm --width 1024 --device b200 --emit tir
goo tile examples/tile_ops --kernel rms_norm --width 37 --emit tir
```

At width 1024 the first command shows `goo_squares` in `local.fragment`
storage, two `T.parallel(1024)` loops and a `T.reduce` between them.
The second adds `goo_values` and a `T.copy`. At width 37 the first loop
sets inactive lanes to zero. Both loops guard the tensor accesses with
`goo_j < 37`, and the scale uses the original width. The `goo_` prefix
keeps local names clear of C++ keywords.

```sh
goo tile examples/tile_ops --kernel softmax --width 37 --emit tir
goo tile examples/tile_ops --kernel rms_norm --device b200 --rows 256 --width 4096 --dtype bfloat16 --emit source
goo tile examples/tile_ops --kernel rms_norm --framework cann --emit source
goo tile examples/tile_ops --kernel rms_norm --framework cpu --emit source
```

The default `--emit plan` prints JSON and requires only Goo.
`--emit tir` prints a
TileLang `PrimFunc`. `--emit source` prints CUDA, AscendC or CPU source.
These two modes use the Python environment above. Inspection builds
a separate driver and never runs the package's `main` or launches the
kernel. Defaults are float32, aligned storage and generic CUDA
(`sm_80` for source generation). Row kernels default to one row
and width 1024. For physical grids, use `--dim NAME=SIZE` per axis.
First occurrences in the last two positions default to 64 and other
axes default to 1. A repeated axis keeps its first size. Use
`--flag NAME` to set a boolean parameter to true. Others are false.
Omit `--kernel` when there is just one choice. Use `module::name` for
ambiguous public names.

## Call from Python

```sh
goo build examples/tile_ops
goo build examples/tile_ops -t pyi
goo wheel examples/tile_ops
```

Import the bytecode with its build directory on the Python path, or
[install the wheel](python.md#install-a-compiled-module). Its
[manifest](../examples/tile_ops/Goo.toml) lists the Python dependencies.
Each public kernel appears once in the generated stub. All tensor
parameters and results appear as `torch.Tensor`.
The `-t python`, `-t extension` and Python-enabled `-t native`
hosts use the same dispatch. TileLang owns device compilation. No
`--cuda` flag is needed for these functions.

## Limits and verification

- Row kernels require contiguous inputs and a nonempty last dimension.
  They allow empty outer dimensions. Physical grids require positive
  dimensions and accept read-only views with positive strides and a
  contiguous last axis. This lets attention read packed projections
  without copying the keys and values. Expanded inputs may require
  `.contiguous()`. Both views require one device, compatible dtypes
  and a storage span that fits signed 32-bit indices.
- Bare tile launches reject tracked inputs while gradient recording
  is enabled, and reject forward tangents. Disable recording for
  inference or supply an explicit backward operation as in the
  [training example](../examples/transformer_kernels). The separate
  [scalar kernel path](kernels.md) supports `#[kernel(grad)]`.
- The first call compiles for a shape, strides, dtype, address alignment,
  device and boolean flags. Float arguments can vary without a new
  compilation. Account for JIT and launch overhead in measurements.
  Reduction order, storage rounding and CUDA TF32 matrix inputs can
  affect results. When CUDA reads a fragment as the left operand of
  a TF32 matrix product, Goo stages it through shared memory to
  redistribute values across lanes. The backend checks resource and
  layout limits.
- [RFC 0313](../rfcs/0313-tilelang-kernels.md) describes the row
  view. [RFC 0314](../rfcs/0314-block-kernels.md) describes physical
  grids, copies and matrix operations. [RFC 0316](../rfcs/0316-tile-parameters.md)
  describes constant parameters and tuning. [RFC 0317](../rfcs/0317-pipeline-bounds.md)
  specifies per-block bounds. Run the
  [compiler checks](compiler.md#check-the-tilelang-backend) to test
  both against real PyTorch tensors.
