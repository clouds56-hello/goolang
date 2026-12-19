# Elementwise CPU and CUDA kernels

A `#[kernel]` function describes one output value. Call it like any Goo
function on scalar inputs. A native library also exposes a loop over
contiguous buffers. A Python extension can run the same calculation on
PyTorch tensors, including a single GPU launch when built with `--cuda`.

The [training operations](../workloads/train_ops/src) package uses a
separate file for clipping. The import makes the helper visible to the
optimizer. Declaration and file order are immaterial.

```rust
use pointwise::clip_gradient;

#[kernel]
pub fn clipped_step(weight: float, gradient: float, rate: float) -> float {
  weight - rate * clip_gradient(gradient)
}
```

With a learning rate of 0.25, a gradient of 2.0 is clipped to 1.0.
The new value of a weight starting at 1.0 is 0.75.

## Build and run

Build from the checkout with [a local compiler](../README.md#try-it).
The scalar tests run on the two portable targets and on native Linux.

```sh
goo test workloads/train_ops
goo test workloads/train_ops -t native
goo build workloads/train_ops -t extension
export PYTHONPATH="$PWD/workloads/train_ops/build"
GOO_OPTIMIZER=clipped_sgd goo run workloads/byte_lm -t native
```

For a GPU-enabled extension, add `--cuda`. The resulting file supports
both CPU and GPU tensors. Loading the NVIDIA driver is lazy. Use
`-t ptx` to write a separate device program for inspection or for
another host.

```sh
goo check workloads/train_ops -t ptx
goo build workloads/train_ops -t ptx
goo build workloads/train_ops -t extension --cuda
export PYTHONPATH="$PWD/workloads/train_ops/build"
GOO_DEVICE=cuda GOO_OPTIMIZER=clipped_sgd goo run workloads/byte_lm -t native
```

The extension needs [CPython development files](python.md#compile-a-python-extension)
and Clang. Device compilation also needs Clang built with the LLVM
NVPTX backend. Check `clang --print-targets` for `nvptx64`. Select another
compiler with `GOO_CLANG`. The compiler generates PTX for `sm_80`. Running
it needs a compatible NVIDIA GPU, a driver that supports the generated
PTX version, and a CUDA-enabled PyTorch installation. The driver loads
and compiles the embedded PTX on first use.

## Call a kernel from Python

With the extension directory on the import path, try this in Python.

```python
import torch
import train_ops

w = torch.tensor([1.0, 2.0, 3.0])
g = torch.tensor([2.0, 0.5, -4.0])
out = train_ops.clipped_step(w, g, 0.25)
torch.testing.assert_close(out, torch.tensor([0.75, 1.875, 3.25]))
```

- All tensor inputs must be ordinary dense contiguous `torch.Tensor`
  values of the same dtype, shape and device. Pass a built-in float or
  integer to broadcast a scalar. Tensor shapes do not broadcast.
- The result has fresh storage and the same shape, dtype and device as
  the inputs. A zero-length dimension produces an empty result.
- The extension takes [DLPack](https://dmlc.github.io/dlpack/latest/python_spec.html)
  references for the duration of the call. For CUDA, select the tensor's
  device before a call. The kernel launches asynchronously on PyTorch's
  current stream. Synchronize producers on other streams before use.
- The interface rejects tensors requiring gradients. There is no
  automatic derivative. For optimizer updates, finish backpropagation
  first and use detached parameters. The [Goo training code](../workloads/byte_lm/src/updates.goo)
  uses `weight.copy_(...)` to copy the result into the parameter's
  existing storage. This final copy is separate from the calculation.

## Types and operations

Use a public, non-generic function with one to sixteen required `float`
parameters and one `float` result. Ordinary arithmetic on Goo scalars
continues to use binary64. Tensor storage selects an additional
implementation at runtime.

| Storage | PyTorch dtype | Arithmetic |
| --- | --- | --- |
| `f16` | `torch.float16` | binary32 |
| `bf16` | `torch.bfloat16` | binary32 |
| `f32` | `torch.float32` | binary32 |
| `f64` | `torch.float64` | binary64 |

These names describe buffer formats. Goo signatures still use `float`.
Each floating operation uses the arithmetic precision shown. Narrowing
to the storage type happens at the final write, with ties rounded to
even. Calls to other kernels use the same arithmetic precision and
do not write intermediate tensors. The compiler disables floating-point
contraction.

Allowed expressions include float literals, local bindings, comparisons,
conditional branches, addition, subtraction, multiplication, unary minus,
`abs` and direct calls to other kernels. The checker rejects cycles, loops,
allocation, side effects, Python calls and operations such as division
that could trap. Reductions, matrix products and custom autograd formulas
are outside this initial interface.

## Call a kernel from C

`goo build workloads/train_ops -t native` produces `libtrain_ops.so`.
The ordinary `goo_fn_clipped_step` scalar function is available alongside
four typed buffer entry points. The suffix selects storage.

```c
#include <stdint.h>
#include <stddef.h>

extern void goo_kernel_clipped_step_f32(
  uint64_t count, void *output, const void *const *inputs, const double *scalars
);

void step(float *out, const float *w, const float *g, uint64_t count) {
  const void *inputs[] = {w, g, NULL};
  double scalars[] = {0.0, 0.0, 0.25};
  goo_kernel_clipped_step_f32(count, out, inputs, scalars);
}
```

Supply one entry in each array per parameter in declaration order.
A null input pointer selects the corresponding scalar. Pass naturally
aligned buffers of at least `count` elements. Output must be disjoint
from all inputs. For zero count no pointers are read. The host owns
the buffers. See [the C test](../tests/fixtures/kernel_host.c) for all
four formats and [native export names](native.md#call-a-shared-library)
for Unicode and qualified symbols.

The standalone `train_ops.ptx` exports matching names. Each entry takes
a 64-bit unsigned count, an output pointer and one input pointer followed
by a binary64 broadcast value per parameter. Launch a one-dimensional
grid covering at least the element count. A thread past the end returns
without touching memory. The [extension host](../src/native/kernels/cuda.c)
uses blocks of 256 threads.

## Verification and measurements

```sh
cargo test --locked --test kernels
cargo test --locked --test kernels ptx_entries -- --ignored
GOO_BENCHMARK=1 cargo test --locked --test kernels tensor_kernels -- --ignored --nocapture
GOO_DEVICE=cuda GOO_PROFILE=1 GOO_BENCHMARK=1 cargo test --locked --test kernels tensor_kernels -- --ignored --nocapture
```

The [PyTorch test](../tests/kernels.py) checks all storage formats, empty
and uneven sizes, rounding ties, exceptional values, error paths, a
non-default CUDA stream and five model updates against a separate
implementation. The optional CUDA profiler checks for one kernel and
no memory copies in a warmed call. Profiling needs a working CUPTI setup.

The optional benchmark updates 4,194,304 binary32 weights. It times the
compiled kernel against the eager expression `w - 0.125 * g.clamp(-1, 1)`.
It includes Python dispatch, allocation and synchronization at sample
boundaries. It excludes build time, imports and first-use initialization.
Each reported value is the median of eleven samples of eight calls after
two warmup samples.

| Local measurement | Goo | PyTorch eager |
| --- | ---: | ---: |
| Ryzen 9 5900X, one CPU thread | 3.7953 ms | 29.3884 ms |
| NVIDIA RTX 3080 Ti | 0.1059 ms | 0.1736 ms |

These measurements use Clang 23.1.5 and CPython 3.14.10. The eager
expression materializes intermediate tensors. The comparison covers a
single clipped update. It does not measure complete model throughput,
compiled PyTorch or multi-threaded CPU execution.
