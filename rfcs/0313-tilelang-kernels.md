# RFC 0313 · Goo row kernels through TileLang

**Status** Implemented
**Opened** 2026-12-29
**Related work** [Numerical kernels](0145-numerical-kernels.md), [kernel gradients](0146-kernel-gradients.md), [last-axis sums](0147-kernel-sums.md), [multiple dispatch](0307-multiple-dispatch.md), [native bindings](0310-native-bindings.md)

## Problem

RMS normalization reduces a row of squared values, uses that result
to scale the original row and applies a shared weight vector. Calling
a host operation after every step can allocate intermediate tensors.
Writing a separate extension for every target imposes a build system,
a host ABI and a device toolchain on a small Goo package.

We want to express the calculation in Goo, reuse TileLang's compiler
and keep the same caller when an Ascend or B200 implementation changes.

## Guide

Save the following program as `energy.goo`.

```rust
use python::torch;
use python::torch::Tensor;

#[kernel(tile)]
pub fn energy(x: Tile) -> float {
  (x * x).sum()
}

fn main() {
  let x = torch::ones([2, 37])$Tensor;
  let result = energy(x);
  torch::testing.assert_close(result, torch::full([2], 37.0));
  println("two rows, 37 each");
}
```

`goo build energy.goo -t tilelang` creates an importable `.pyc`.
With the [runtime dependencies](../docs/tilelang.md#try-it),
`goo run energy.goo -t tilelang` prints `two rows, 37 each`.

Declaring `energy` with `-> Tile` fails because `sum()` returns a
scalar per row. Return `float` for a reduction, or use the scalar
in a vector expression such as `x / (x * x).sum().sqrt()`.

The [example package](../examples/tile_ops/src) defines one
`rms_norm` with a default, a B200 launch size and a separate CANN
calculation. The [host](../examples/tile_ops/src/main.goo) imports
one function.

## Rules

### Source and types

- `#[kernel(tile)]` introduces a restricted body on an ordinary
  package function. Types, parameter names and the result are explicit.
  Each parameter is a single immutable binding. Generics, defaults,
  implementation methods, overloads and tests are excluded.
- A `Tile` input reads a row along the last axis. A `Row` reads a
  one-dimensional argument shared by all rows. At least one `Tile`
  supplies the outer shape. `float` inputs are runtime scalars.
- Within the body both kinds of tensor yield vectors. Numeric literals
  must fit finite float32. Immutable `let` bindings may name expressions
  of shape `Tile` or `float`. The body ends in an expression or a final
  `return expr;`. Unary minus and `abs`, `sqrt`, `rsqrt`, `exp`, `log`
  and `tanh` preserve shape. Arithmetic `+`, `-`, `*` and `/` broadcasts a
  scalar when the other operand is a vector. `sum`, `mean`, `min` and
  `max` take a vector and produce a scalar. These methods are intrinsic
  to the tile body. Arbitrary calls, mutation, indexing and control
  flow are errors.
- The result shape must match the annotation. A `Tile` result has the
  input shape and dtype. A `float` result drops the last dimension and
  uses float32. Both results are fresh PyTorch tensors. Scalar arguments
  retain Goo's host `float` type. Host tensor arguments and results
  have type `python::torch::Tensor`, including in generated Python stubs.

### Target selection

A group contains exactly one default in its file module. Define an
override by repeating the same name, visibility, parameter names,
parameter types and return type with a selector. The compiler checks
all bodies and folds the group into one callable before host type
checking. Ordinary file imports, package qualification and independent
declaration order apply.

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
keys and missing defaults. `threads` is optional on a default or a CUDA
implementation and accepts powers of two from 32 to 1024. It affects
only CUDA and defaults to 128. The author is responsible for equivalent
results across implementations.

### Lowering and execution

1. Check shape and data dependencies in source order. Starting from the
  result, schedule each live reduction once, then the final expression.
  An unused reduction is still checked. Pure arithmetic can be evaluated
  again in a later loop. A reduction result stays in the kernel.
2. Compile the host as ordinary Goo with a private adapter. The linked
  IR records the checked variants. `goo build -t tilelang` requires a
  tile declaration and emits CPython bytecode without invoking Python.
  The adapter builds TileLang IR directly using its
  [builder API](https://tilelang.com/autoapi/tilelang/language/eager/builder/index.html).
3. Validate that tensors share device and dtype and have ordinary
  contiguous storage. Tile shapes must agree. A row vector has the last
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
  Misaligned input addresses select scalar global accesses. Serial CPU
  and Ascend loops use constant scratch space for each reduction.
5. The module caches plans and compiled functions, up to 128 entries.
  Kernel identity, device including its index, flattened row count,
  width, dtype and alignment determine reuse. Scalar values and input
  identities do not. Use the input device and its current stream. Keep
  input storage alive on that stream. Compilation and launch errors
  propagate. No implicit host transfer or alternate-device retry occurs.

## Alternatives and costs

A direct PTX emitter gives control over one target but requires Goo to
own its instruction selection and scheduling. A thin binding to existing
Python kernels leaves device calculations outside the language. Generating
Python source would add another source language and toolchain step.

A restricted expression graph makes intermediate reductions and shape
errors explicit. It also restricts layout, memory placement and control
flow. TileLang's builder is a version-sensitive dependency. The example
pins the tested version. JIT latency, device availability, launch overhead
and floating-point reduction order remain observable.

## Compatibility

This adds a new attribute form. Existing `#[kernel]`, `#[kernel(sum)]`,
`#[kernel(grad)]` and PTX behavior continue unchanged. Tile functions
require a Python host and work with CPython bytecode or Python-enabled
native code. WebAssembly cannot run that host. Tile functions reject
tracked gradients in this version. They do not infer backward kernels.

## Verification

The [CLI tests](../tests/cli/tilelang.rs) cover diagnostics, module
boundaries, deterministic bytes, target selection and generated stubs.
The [tensor checks](../tests/fixtures/tilelang_kernels.py) compare Goo
results with PyTorch and cover shape failures, offset views, scalar
reuse, gradients, stream changes and missing dependencies.

```sh
cargo test --locked --test cli tilelang::
cargo test --locked --test cli tilelang:: -- --include-ignored
GOO_DEVICE=cuda cargo test --locked --test cli tilelang::run_with_real -- --ignored
```

Set `GOO_TEST_NATIVE=1` to include the native extension and executable.
`goo tile --emit plan` checks selection without the backend. The optional
TIR and source checks use the real TileLang compiler without running
the input program.

## Open questions

How should a Goo author describe a matrix tile, reuse shared memory or
supply a custom backward kernel? Which schedules should be selected by
measurement? These extensions can be evaluated independently.

## Decision and evidence

Start with last-axis computations because they cover both normalization
and softmax with an observable reduction and a single launch. The
[front end](../src/tilelang/graph.rs) checks the calculation. The
[Goo adapter](../src/tilelang/runtime.goo) owns target-specific lowering.
Local tests with TileLang 0.1.16 and PyTorch 2.15.0 executed on CPU and
an RTX 3080 Ti. The B200 variant cross-compiled to an `sm_100` cubin.
The CANN variant generated AscendC. Execution on those last two devices
is unverified.
