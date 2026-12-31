# RFC 0313 · Explicit kernel schedules through TileLang

**Status** Implemented
**Opened** 2026-12-29
**Related work** [Numerical kernels](0145-numerical-kernels.md), [kernel gradients](0146-kernel-gradients.md), [last-axis sums](0147-kernel-sums.md), [multiple dispatch](0307-multiple-dispatch.md), [native bindings](0310-native-bindings.md)

## Problem

RMS normalization reduces a row of squared values, uses that result
to scale the original row and applies a shared weight vector. Calling
a host operation after every step can allocate intermediate tensors.
Writing a separate extension for every target imposes a build system,
a host ABI and a device toolchain on a small Goo package.

A kernel author needs to control which values survive between loops,
whether a buffer lives in a fragment or shared memory, and when a block
performs a reduction. We want to express those choices in Goo, reuse
TileLang's compiler and keep the same caller when an Ascend or B200
implementation changes.

## Guide

Save the following program as `energy.goo`.

```rust
use python::torch;
use python::torch::Tensor;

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

fn main() {
  let x = torch::ones([2, 37])$Tensor;
  let result = energy(x);
  torch::testing.assert_close(result, torch::full([2], 37.0));
  println("two rows, 37 each");
}
```

`goo build energy.goo` creates an importable `.pyc`.
With the [runtime dependencies](../docs/tilelang.md#try-it),
`goo run energy.goo` prints `two rows, 37 each`.

The launch assigns one row to each block. The parallel loop writes
all squared values to a fragment. The reduction produces one float32
value per row. Moving `out[row] = tile::reduce_sum(a);` inside the
parallel loop is an error. Finish the parallel writes before reducing.

The [example package](../examples/tile_ops/src) defines one
`rms_norm` with a default, a B200 implementation that reuses a cached row
and a CANN implementation using square root and division.
The [host](../examples/tile_ops/src/main.goo) imports one function.

## Rules

These rules describe the single row grid. [RFC 0314](0314-block-kernels.md)
extends the same attribute and target selection to physical tensor grids,
boolean flags, paired results and explicit backward programs.

### Signature and shape

- `#[kernel(tile)]` introduces a restricted body on an ordinary package
  function. Each parameter has a single immutable name and the type
  `Tensor` or `float`. Require at least one tensor and a `Tensor` result.
  Type parameters, value defaults, implementation methods, overloads
  and tests are excluded. [RFC 0316](0316-tile-parameters.md) adds
  constant parameters and optional CUDA tuning for `threads`.
  The host sees `python::torch::Tensor` for tensor parameters
  and results, including in generated stubs.
- Bind the two logical dimensions once with `let (m, n) = x.shape;`.
  `n` is the physical last dimension and `m` is the product of the
  leading dimensions. A vector used as `x` has one row. This shape
  view applies only inside a tile function.
- A shape source, an argument to `tile::empty_like` or a two-index
  tensor access requires the full input shape. A single-index input
  or a whole input passed directly to `tile::copy` requires a vector
  of length `n` shared by all rows. Reject mixed uses. An unused tensor
  parameter defaults to the full shape.
- Allocate exactly one fresh output before the launch. An output from
  `tile::empty_like(x)` retains the shape and dtype of `x`.
  `tile::empty::<f32>([m])` produces one float32 per row and drops the
  last dimension on return. End the function with that binding or
  `return out;`. Both forms yield a tensor, including for a scalar
  reduction of a one-dimensional input.

### Launch, buffers and synchronization

- Write one `with row = tile::kernel(m)` block. The optional named
  argument `threads` belongs on the launch. The grid and column count
  must refer to the corresponding shape bindings. Names can vary.
- At launch scope allocate temporary storage using
  `tile::alloc_fragment::<f32>([n])` or `tile::alloc_shared::<f32>([n])`.
  Each allocation is private to a row. On CUDA a fragment distributes
  elements across the threads, while shared storage is visible to the
  block. The binding is immutable and its contents can be overwritten.
- `for j in tile::parallel(n)` executes its body once per logical column.
  Address the current matrix element as `x[row, j]` and the current
  vector or scratch element as `a[j]`. Each iteration must write at
  least one element. The loop index and its locals expire at the end
  of the loop. The next loop may reuse their names.
- `tile::copy(src, dst)` at launch scope transfers a complete row.
  Accessible regions include matrix rows `x[row, ..]`, whole vectors
  and scratch buffers. Source and destination must differ.
- An input is read-only. Scratch must be filled by a copy or a parallel
  store before a read. A store in a lane makes that element available
  to subsequent statements in the same lane. A completed loop makes
  the buffer available to all subsequent operations. An output is
  write-only and must be filled exactly once. Write a row scalar
  with `out[row]` at launch scope.
- Reduce a completed scratch buffer with `tile::reduce_sum`,
  `tile::reduce_mean`, `tile::reduce_min` or `tile::reduce_max` at launch
  scope. These operations produce float32 scalars. Finite numeric
  literals, indices and `float` parameters participate in float32
  arithmetic. Scalar expressions support `+`, `-`, `*`, `/`, unary minus
  and the methods `abs`, `sqrt`, `rsqrt`, `exp`, `log` and `tanh`.
- An immutable scalar `let` captures its value at the binding, including
  a read from storage overwritten later. Its annotation, if present, is
  `f32` or `float`. Names must be fresh in their scope. Additional
  control flow, arbitrary calls, nested loops, offsets and indirect
  indexing are outside this subset. These restrictions let the compiler
  check bounds, initialization and independence of parallel stores.

### Target selection

A group contains exactly one default in its file module. Define an
override by repeating the same name, visibility, parameter names,
parameter types and return type with a selector. The compiler checks
all bodies, requires the same input and output shapes and folds the
group into one callable before host type checking. Ordinary file
imports, package qualification and independent declaration order apply.

| Selector | Meaning |
| --- | --- |
| `device: "b200"` | Exact CUDA device model |
| `framework: "cuda"` | Any CUDA device without a more specific override |
| `framework: "cann"` | Ascend via a PyTorch NPU tensor |
| `framework: "cpu"` | CPU via TileLang's C target |
| No selector | Any supported target lacking an override |

A model match takes precedence over its framework, then the default.
The initial model names are `a100`, `rtx_3080_ti`, `h100`, `h200`,
`b100` and `b200`. Device names use lowercase underscore-delimited model
tokens from the CUDA device name. An architecture alone cannot identify
a model. An unknown physical model may still match `cuda`. An unknown
selector in source or on the command line is an error.

Device selectors imply CUDA. An explicit matching framework is
redundant and has the same key. Reject conflicting selectors, repeated
keys and missing defaults. `threads` is optional in the default or a CUDA
implementation and accepts powers of two from 32 to 1024. It affects
only CUDA and defaults to 128. The author is responsible for equivalent
results across implementations.

### Lowering and execution

1. Check each launch in source order. Record allocations, copies,
  reductions, scalar value IDs and stores in an ordered program.
  Preserve each parallel loop with its index and body. Use the same
  checked program for target inspection and execution. Keep the expanded
  syntax of each implementation for source inspection. In HIR a
  `TileKernel` groups the `TileVariant` bodies and their source spans.
  [RFC 0319](0319-typed-tile-buffers.md) describes their buffer types
  and the effects of each checked call.
2. Compile the host as ordinary Goo with a private adapter. Its MIR and
  linked IR use a `TilePlan` reference to the checked kernel. The linked
  `tiles` table holds the variants. [Explicit tile arguments](0316-tile-parameters.md)
  can add entries to `tile_specializations`. The default `goo build`
  emits CPython bytecode without invoking Python. The Python and native
  emitters encode reachable plans as private module data. Module
  initialization decodes each plan once. The launch passes the resulting
  object to the adapter. Source text and the compiler AST stay out of the
  runtime plan.
  The adapter builds TileLang IR directly using its
  [builder API](https://tilelang.com/autoapi/tilelang/language/eager/builder/index.html).
3. Validate that tensors share device and dtype and have ordinary
  contiguous storage. Matrix shapes must agree. Vectors have the last
  axis length. Support float32, float16 and bfloat16 storage with
  float32 arithmetic and accumulation. The CPU adapter accesses BF16
  through a uint16 view and rounds stores to nearest, ties to even.
  Require a positive last dimension and signed 32-bit element counts.
  Empty outer dimensions return an empty output before compilation.
4. Use one CUDA block per row. Pad work to the block size and mask
  inactive loads and stores. The sum identity is zero, the min identity
  positive infinity and the max identity negative infinity. A mean
  divides by the true width. Min and max propagate NaNs on every
  backend. A single lane writes a scalar result.
  Aligned transfers of unpadded rows use `T.copy`. Other copies use
  elementwise loads and stores so padding never accesses a tensor.
  Misaligned input addresses select scalar global accesses. CPU and
  Ascend use serial column loops. CPU launches reuse temporary storage
  across rows and pass large buffers as workspace to the compiled C
  function to limit stack usage.
5. The module owns its plans for its lifetime. A separate cache holds
  up to 128 compiled entries. The kernel and its tile arguments, device
  including its index, flattened row count,
  width, dtype and alignment determine reuse. Scalar values and input
  identities do not. Use the input device and its current stream. Keep
  input storage alive on that stream. Compilation and launch errors
  propagate. No implicit host transfer or alternate-device retry occurs.
6. A CPython module can use the [optional PyO3 helper](../python_runtime/src/tile.rs)
  on cache hits for ordinary CUDA tensors on the current device. The plan
  names the input that determines the primary dtype. The helper checks the
  live arguments and looks up the same bounded cache. A miss hands control
  to Goo before launching. Only Goo compiles, tunes or inserts an entry.
  A launch error is final. No retry can run a kernel twice. The private
  `tile_cache_v1` entry point versions the shared key and entry formats.
  A missing helper leaves both row and block calls on the Goo path.

## Alternatives and costs

A direct PTX emitter gives control over one target but requires Goo to
own its instruction selection and scheduling. A thin binding to existing
Python kernels leaves device calculations outside the language. Generating
Python source would add another source language and toolchain step.

The earlier row-expression design inferred when to launch loops and
which values to recompute. That hid the choice between reloading a row
and keeping it in a fragment. Writing the schedule takes more code and
makes memory pressure the kernel author's responsibility. The row
grid supports last-axis operations. [Physical grids](0314-block-kernels.md)
use the same launch form for matrix tiles and pipelines.

TileLang's builder is a version-sensitive dependency. The example pins
the tested version. JIT latency, device availability, launch overhead and
floating-point reduction order remain observable.

## Compatibility

This revision removes the earlier `Tile` and `Row` parameter types,
implicit vector expressions and attribute-level `threads` setting.
Use `Tensor`, explicit buffers and loops, and set `threads` on
`tile::kernel`. Existing `#[kernel]`, `#[kernel(sum)]`,
`#[kernel(grad)]` and PTX behavior continue unchanged. Tile functions
require a Python host and work with CPython bytecode or Python-enabled
native code. WebAssembly cannot run that host. Tile functions reject
tracked gradients in this version. They do not infer backward kernels.

## Verification

The [CLI tests](../tests/cli/tilelang.rs) cover diagnostics, module
boundaries, deterministic bytes, target selection and generated stubs.
The [probe kernels](../tests/fixtures/tilelang_probes.goo) exercise
scalar outputs, shared memory, copies and read order.
The [tensor checks](../tests/fixtures/tilelang_kernels.py) compare Goo
results with PyTorch and cover shape failures, offset views, scalar
reuse, gradients, stream changes and missing dependencies.

```sh
cargo test --locked --test cli tilelang::
cargo test --locked --test cli tilelang:: -- --include-ignored
GOO_DEVICE=cuda cargo test --locked --test cli tilelang::run_with_real -- --ignored
```

Set `GOO_TEST_NATIVE=1` to include the native extension and executable.
`goo tile --emit schedule` lists the selected operations in execution
order. `goo tile --emit plan` prints the full preview as JSON. Both
work without the backend. The optional
TIR and source checks use the real TileLang compiler without running
the input program.

## Open questions

How should Goo associate an explicit backward program with a forward
function automatically? Which schedules should be selected by measurement?

## Decision and evidence

Use explicit launches and column loops for last-axis computations.
An earlier host expansion serialized the entire program as a string
literal with the source span of the kernel body. That made inspection
report a `str` and put decoding on the launch path. The
[inspection tests](../tests/cli/tilelang.rs) check the retained device
syntax, symbolic host load and ordinary string literals. The
[playground checks](../site/tests/cli.ts) compare the listing and
the JSON preview with the CLI.

The [front end](../src/tilelang/schedule.rs) checks the schedule. The
[Goo adapter](../src/tilelang/runtime.goo) builds the target IR. The
default RMSNorm emits two parallel loops with a reduction between them,
including for a padded width of 37. The aligned B200 implementation adds
a fragment and a copy. Local tests with TileLang 0.1.16 and PyTorch
2.15.0 executed RMSNorm and softmax on CPU and an RTX 3080 Ti. Both
kernels cross-compiled to `sm_100` cubins and generated AscendC.
Execution on B200 and Ascend is unverified.
