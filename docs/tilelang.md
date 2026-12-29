# Write a TileLang kernel in Goo

A `#[kernel(tile)]` function describes a calculation over one row of a
tensor. Goo checks the expressions and chooses a schedule. On the first
call for a shape and target, a [Goo adapter](../src/tilelang/runtime.goo)
builds a [TileLang primitive function](https://tilelang.com/autoapi/tilelang/language/eager/builder/index.html)
and hands it to the [TileLang compiler](https://www.tilelang.com/autoapi/tilelang/jit/index.html).
You write the host and device calculation in Goo.

## Try it

From a checkout with [Goo on PATH](../README.md#try-it), run either
command without installing Python, a GPU toolkit or TileLang.

```sh
goo build examples/tile_ops -t tilelang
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
goo run examples/tile_ops -t tilelang
```

Goo defaults to CPython 3.14. Match the interpreter with
`--python-version 3.13` or `--python-version 3.12` where appropriate,
both when producing bytecode and when running it.

The example picks CUDA if PyTorch reports it available. A CUDA run
requires a compatible NVIDIA driver, CUDA toolkit and PyTorch build.
To choose the tensors the example creates, set `GOO_DEVICE`.

```sh
GOO_DEVICE=cpu goo run examples/tile_ops -t tilelang
GOO_DEVICE=cuda goo run examples/tile_ops -t tilelang
```

Expect `RMSNorm and softmax matched PyTorch on cpu` or the corresponding
device name. TileLang may also log compilation. `GOO_DEVICE` belongs to
the example. A library always dispatches on the tensors it receives.

Run `goo test examples/tile_ops -t tilelang` for a CPU check with large,
equal inputs. Subtracting the maximum keeps softmax finite and each
output should be `1 / 37`.

## Compute over the last dimension

[Softmax](../examples/tile_ops/src/softmax.goo) subtracts a maximum,
then divides the exponentials by their sum. The two reductions stay
inside a single kernel launch.

```rust
#[kernel(tile)]
pub fn softmax(x: Tile) -> Tile {
  let scores = (x - x.max()).exp();
  scores / scores.sum()
}
```

For a `[2, 7, 37]` tensor, Goo schedules 14 independent rows of
37 elements. A `Tile` result has the same shape and dtype as the input.
A `float` result produces a float32 tensor of shape `[2, 7]`.
A vector reduced to a scalar gives a rank-zero tensor.

```rust
#[kernel(tile)]
pub fn energy(x: Tile) -> float {
  (x * x).sum()
}
```

| Parameter | Call with | Meaning in the body |
| --- | --- | --- |
| `x: Tile` | A PyTorch tensor of rank one or more | The current row |
| `weight: Row` | A vector of length `x.size(-1)` | The same values in every row |
| `eps: float` | A number | A runtime scalar shared by every lane |

Include at least one `Tile`. All `Tile` inputs have the same shape.
All tensors must be contiguous, on the same device, and have the same
dtype, one of `float32`, `float16` or `bfloat16`. Arithmetic and reductions
use float32. The output is fresh and inputs keep their original storage.
Changing a scalar such as `eps` reuses the compiled kernel.

Use immutable `let` bindings, numeric literals, unary minus, `+`, `-`,
`*` and `/`. A scalar broadcasts across the row. The methods `abs`,
`sqrt`, `rsqrt`, `exp`, `log` and `tanh` work on vectors and scalars.
`sum`, `mean`, `min` and `max` reduce a vector to a scalar. A NaN in the
row propagates through `min` and `max`. End the body
with the result expression or `return value;`. Keep Python calls,
allocation, indexing and control flow in the host function.

## Override a target

The [normalization example](../examples/tile_ops/src/norm.goo) uses
the same Goo name and parameter names for all implementations.

```rust
#[kernel(tile)]
pub fn rms_norm(x: Tile, weight: Row, eps: float) -> Tile {
  let scale = ((x * x).mean() + eps).rsqrt();
  x * scale * weight
}

#[kernel(tile, device: "b200", threads: 256)]
pub fn rms_norm(x: Tile, weight: Row, eps: float) -> Tile {
  let scale = ((x * x).mean() + eps).rsqrt();
  x * scale * weight
}

#[kernel(tile, framework: "cann")]
pub fn rms_norm(x: Tile, weight: Row, eps: float) -> Tile {
  let rms = ((x * x).mean() + eps).sqrt();
  x / rms * weight
}
```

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

CUDA uses 128 threads per block by default. Set `threads` to a power of
two from 32 through 1024 on the default or a CUDA implementation.
On the default this setting affects CUDA launches only. Goo masks
padding when the width is not a multiple of the thread count.
Test that your variants agree with a reference before measuring them.

## Inspect the generated code

```sh
goo tile examples/tile_ops --kernel softmax --width 37 --emit tir
goo tile examples/tile_ops --kernel rms_norm --device b200 --rows 256 --width 4096 --dtype bfloat16 --emit source
goo tile examples/tile_ops --kernel rms_norm --framework cann --emit source
goo tile examples/tile_ops --kernel rms_norm --framework cpu --emit source
```

The default `--emit plan` requires only Goo. `--emit tir` prints a
TileLang `PrimFunc`. `--emit source` prints CUDA, AscendC or CPU source.
These two modes use the Python environment above. Inspection builds
a separate driver and never runs the package's `main` or launches the
kernel. Defaults are one row, width 1024, float32 and generic CUDA
(`sm_80` for source generation). The preview assumes aligned storage.
Omit `--kernel` when there is just one choice. Use `module::name` for
ambiguous public names.

## Call from Python

```sh
goo build examples/tile_ops -t tilelang
goo build examples/tile_ops -t pyi
goo wheel examples/tile_ops
```

Import the bytecode with its build directory on the Python path, or
[install the wheel](python.md#install-a-compiled-module). Its
[manifest](../examples/tile_ops/Goo.toml) lists the Python dependencies.
Each public kernel appears once in the generated stub. `Tile` and `Row`
parameters and both kinds of result appear as `torch.Tensor`.
Ordinary `-t python`, `-t extension` and Python-enabled `-t native`
hosts use the same dispatch. TileLang owns device compilation. No
`--cuda` flag is needed for these functions.

## Limits of the first implementation

- This is a forward-only row model. For inference on trainable
  parameters, disable gradient recording or detach the inputs. Forward
  gradients are unsupported. The separate [scalar kernel path](kernels.md)
  still supports `#[kernel(grad)]`.
- Input element counts must fit a signed 32-bit index. Empty outer
  dimensions return an empty result. The last dimension must be nonempty.
  Transposed or expanded storage may need an explicit `.contiguous()`.
- A first call compiles for a shape, dtype, address alignment and
  device. Subsequent calls can reuse that code. Account for both
  compilation and launch overhead when evaluating short workloads.
  Floating-point rounding and reduction order can vary by backend.
- Matrix tiling, user-defined memory layouts and backward kernels are
  outside this first subset. [RFC 0313](../rfcs/0313-tilelang-kernels.md)
  records the contract and how to run the backend checks.
