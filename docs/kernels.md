# CPU and CUDA kernels

To combine a row reduction with more arithmetic, see
[TileLang kernels](tilelang.md). Use `#[kernel(tile)]` to write the
launch, parallel loops and memory operations in Goo. Each framework
or device can supply its own implementation. The scalar
forms below also support gradients and standalone targets.

A `#[kernel]` function describes one scalar calculation. Call it like any Goo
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
- By default the result has fresh storage on the same device. Elementwise kernels
  preserve shape and dtype, including zero-length dimensions.
- The extension takes [DLPack](https://dmlc.github.io/dlpack/latest/python_spec.html)
  references for the duration of the call. For CUDA, select the tensor's
  device before a call. The kernel launches asynchronously on PyTorch's
  current stream. Synchronize producers on other streams before use.
- Kernels without `grad` require detached inputs. Finish backpropagation
  before applying an optimizer update.

## Reuse a PyTorch tensor

Pass a writable tensor with `out=` to put a forward result directly
into existing storage on CPU or CUDA. The [clipped SGD optimizer](../workloads/byte_lm/src/updates.goo)
uses the same detached weight as both input and output. This avoids a
temporary tensor and a copy for each parameter.

```python
import torch
import train_ops

p = torch.nn.Parameter(torch.tensor([1.0, 2.0, 3.0]))
p.grad = torch.tensor([2.0, 0.5, -4.0])
weight = p.detach()
result = train_ops.clipped_step(weight, p.grad, 0.25, out=weight)
assert result is weight
torch.testing.assert_close(p, torch.tensor([0.75, 1.875, 3.25]))
```

In Goo the call is `kernels.clipped_step(weight, p.grad, rate, out: weight)`.
Keep the [detached view](https://docs.pytorch.org/docs/stable/generated/torch.Tensor.detach.html)
in a variable. Calling `detach()` twice gives two different tensor
objects covering the same memory. Such overlaps are rejected.

- Supply at least one tensor input, all inputs positionally and only
  `out` by keyword. Use ordinary contiguous tensors on the same device.
  Match the result's shape and dtype exactly, including the
  [widened output of a sum](#sum-over-the-last-dimension). The extension
  returns the destination unchanged in size and identity.
- For an elementwise kernel the destination can be the exact same
  object as one or more inputs. All other inputs must be disjoint from
  it. A sum always needs a disjoint destination. Empty spans are safe.
  Keep other operations away from the destination until the update
  finishes. On CUDA, order accesses across streams.
- Omit `out` to differentiate through a kernel. With `out`, tensors
  requiring gradients or carrying forward-mode tangents are rejected
  even on `grad` kernels. The output must have a version counter.
  Inference tensors lack one. Choose writable storage whose aliases
  share PyTorch's version tracking.
- A failed validation leaves the tensor and its version unchanged.
  Before the write, the extension [increments the version](https://docs.pytorch.org/docs/stable/generated/torch.autograd.graph.increment_version.html)
  once, even for an empty result. That lets backward detect a stale
  saved parameter. Execution errors after dispatch can leave an
  advanced counter or a partially written destination.

Rebuild older kernel extensions before using this API. See
[RFC 0178](../rfcs/0178-tensor-kernel-outputs.md) and the
[storage and gradient tests](../tests/kernel_outputs.py).

## Reuse a CPU output buffer

Use `out=` on an extension kernel to operate directly on contiguous
floating-point storage. This works with Python arrays, memoryviews and
NumPy arrays. For instance, after building `train_ops` as above, this
program needs only the compiled extension and Python's standard library.

```python
from array import array
import train_ops

weights = array("f", [1, 2, 3])
grad = memoryview(array("f", [2, 0.5, -4])).toreadonly()
next_weights = array("f", [0]) * 3
result = train_ops.clipped_step(weights, grad, 0.25, out=next_weights)
assert result is next_weights
print(result.tolist())
```

```text
[0.75, 1.875, 3.25]
```

Supply at least one input buffer. All buffer inputs must have the same
shape and element type. Exact Python `int` and `float` arguments broadcast
over that shape. Pass all inputs positionally and supply a writable
output by keyword. The call returns the same output object.

| Kernel | Input | Output |
| --- | --- | --- |
| Elementwise | Native-endian float16, float32 or float64 | Same shape and element type |
| Last-axis sum | Float16 | One float32 per row |
| Last-axis sum | Float32 or float64 | Same element type, one value per row |

For a sum, remove the final dimension from the output shape. Summing
a vector writes a scalar. With Python arrays, create a rank-zero view
using `memoryview(array("f", [0])).cast("B").cast("f", [])`. An empty
row still writes zero.

The extension requests aligned C-contiguous storage through the
[Python buffer protocol](https://docs.python.org/3.14/c-api/buffer.html).
It runs the compiled loop on those buffers without copying through Goo.
Inputs can be read-only or share storage with each other. Keep the
output disjoint from every input. A failed size, format or overlap
check leaves the destination unchanged. Keep other writers away from
all participating arrays during the call. All views are released
before returning to the caller.

The buffer call uses the CPU forward operation, including for a
`grad` kernel. Keep buffers and PyTorch tensors in separate calls.
NumPy arrays follow the buffer rules. See [RFC 0169](../rfcs/0169-python-kernel-buffers.md)
for validation and [the tests](../tests/fixtures/kernel_buffers.py)
for view lifetimes and failure cases.

The [Goo training step](../workloads/buffer_step.goo) calls
`train_ops::clipped_step(weights, gradient, 0.25, out: scratch)` and
swaps the arrays after each step. Run it with the same `PYTHONPATH`
used for `train_ops`.

```sh
goo run workloads/buffer_step.goo -t python
goo run workloads/buffer_step.goo -t native
GOO_TIMING=1 goo run workloads/buffer_step.goo -t native
```

The short run prints `[0.5, 1.75, 3.5, 4.0625]`. Timing mode applies
64 updates to 1,048,576 weights and checks every result after the loop.
On a Ryzen 9 5900X with CPython 3.14, the median loop took 31.0 ms
with Goo bytecode and 38.0 ms with a native Goo executable. Each
median covers five fresh processes using the same extension. This
measures the update loop, including dispatch and swapping arrays.
Allocation, a warmup call and the final check are outside the timer.

## Differentiate a kernel

Use `#[kernel(grad)]` for an operation inside a model. For example, save
the following as `gates.goo` and run
`goo build gates.goo -t extension -o gates.so`.

```rust
#[kernel(grad)]
pub fn gated_square(x: float, gain: float) -> float {
  if x > 0.0 { x * x * gain } else { 0.0 }
}
```

Call the extension from the same directory.

```python
import torch
import gates

x = torch.tensor([-1.0, 0.0, 2.0], requires_grad=True)
y = gates.gated_square(x, 0.5)
y.sum().backward()
torch.testing.assert_close(x.grad, torch.tensor([0.0, 0.0, 2.0]))
```

PyTorch supplies the incoming gradient. Goo computes all requested input
gradients in one CPU pass or one CUDA launch. A tensor can occur several
times in a call. PyTorch adds the contributions for each occurrence.
Built-in numeric scalars broadcast without requesting a gradient.
The differentiable interface also accepts contiguous `torch.nn.Parameter`
inputs. An incoming gradient may itself be a parameter. Goo uses its
value without recording a second derivative. Use `torch.no_grad()` or
inference mode to skip recording.

The compiler follows the branch taken by each element. At exactly zero
the example chooses the constant branch. The derivative of `abs` at
zero is zero. Calls to other kernels participate even when the helper
has no `grad` annotation. Storage conversion uses the identity derivative.
The arithmetic precision follows the table below.

The [PyTorch adapter](../src/native/kernels/autograd.c) uses
[`save_for_backward`](https://docs.pytorch.org/docs/2.15/notes/extending.html)
for the original inputs. PyTorch checks for in-place changes and can
apply saved-tensor hooks. Backward recomputes scalar intermediates. A
zero-stride incoming gradient from a sum uses one broadcast value.
Other non-contiguous gradients may need a contiguous copy. Only first-order
reverse differentiation is supported. Asking for `create_graph=True`
raises an error.

## Sum over the last dimension

Use `#[kernel(sum)]` for a row sum or `#[kernel(sum, grad)]` to also
generate a backward pass. The function returns the contribution of one
element. A scalar Goo call, even inside another kernel, evaluates just
that contribution.

```rust
#[kernel(sum, grad)]
pub fn sum_squares(x: float) -> float {
  x * x
}
```

For `[[3, 4], [-2, 0]]` the tensor call returns `[25, 4]`. Passing
upstream gradients `[1, 3]` yields `[[6, 8], [-12, 0]]` for the input.
See the [runnable example](../rfcs/0147-kernel-sums.md#guide).

- An input of shape `[..., width]` gives shape `[...]`. A vector gives
  a scalar tensor. An empty row sums to positive zero. A zero outer
  dimension gives an empty result. Rank-zero inputs raise `ValueError`.
- Contributions, accumulators, results and upstream gradients use
  binary32 for `f16`, `bf16` and `f32` inputs, and binary64 for `f64`.
  Input gradients keep the original storage type.
- CPU and CUDA use the same reduction order. Each row has 32 partial
  sums. Column `i` contributes to slot `i % 32` in ascending order.
  The upper half is added to the lower half at distances 16, 8, 4, 2
  and 1. Rounding can differ from `values.map(sum_squares).sum()`
  or `x.square().sum(-1)`.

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
Each floating operation uses the arithmetic precision shown. When needed,
narrowing happens at the final write, with ties rounded to
even. Calls to other kernels use the same arithmetic precision and
do not write intermediate tensors. The compiler disables floating-point
contraction.

Allowed expressions include float literals, local bindings, comparisons,
conditional branches, addition, subtraction, multiplication, unary minus,
`abs` and direct calls to other kernels. The checker rejects cycles, loops,
allocation, side effects, Python calls and operations such as division
that could trap. The only reduction is a sum over the last dimension.
Use the host library for matrix products.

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

For `#[kernel(grad)]`, an additional entry computes a vector-Jacobian
product. For example, `goo build gates.goo -t native` exports this function.

```c
extern void goo_vjp_gated_square_f32(
  uint64_t count, const void *upstream, uint64_t group,
  void *const *gradients, const void *const *inputs, const double *scalars
);
```

Use a matching storage format for each buffer. Set `group` to one for
one upstream value per element, zero for a single broadcast value or a
positive group size for a shared value per consecutive group. Supply
one output pointer per parameter. Use null to skip a gradient. The output
buffers must be disjoint from one another and from all inputs. A device
entry takes the same first three arguments, then an output pointer, an
input pointer and a binary64 scalar per parameter. See the [C host
test](../tests/fixtures/grad_host.c).

For a sum the suffix specifies the input format. The entry takes two
counts, `rows` and `width`. For example, an `f16` call to the example
above uses binary16 inputs and writes one binary32 value per row.

```c
extern void goo_sum_sum_squares_f16(
  uint64_t rows, uint64_t width, void *output,
  const void *const *inputs, const double *scalars
);
```

Zero rows need no buffers. For zero columns only `output` is required.
Launch the PTX sum with 32 threads per row in blocks divisible by 32.
For the backward call use `rows * width` as the count, `width` as the
group size and the result format for the upstream buffer. For a shared
seed use group size zero. The backward grid uses one thread per input
element. See the [C sum test](../tests/fixtures/sum_host.c).

## Verification and measurements

```sh
cargo test --locked --test kernels
cargo test --locked --test kernels ptx_ -- --ignored
GOO_BENCHMARK=1 cargo test --locked --test kernels -- --ignored --test-threads=1 --nocapture
GOO_DEVICE=cuda GOO_PROFILE=1 GOO_BENCHMARK=1 cargo test --locked --test kernels -- --ignored --test-threads=1 --nocapture
```

The [PyTorch test](../tests/kernels.py) checks all storage formats, empty
and uneven sizes, rounding ties, exceptional values, error paths, a
non-default CUDA stream and five model updates against a separate
implementation. The optional CUDA profiler checks for one kernel and
no memory copies in warmed calls with and without `out`. Profiling on
CUDA needs a working CUPTI setup. The [optimizer comparison](../workloads/byte_lm/README.md#compare-clipped-sgd-updates)
includes a CPU allocation profile and timings for a complete step.

The [derivative checks](../tests/gradients.py) compare with PyTorch and
finite differences, exercise saved tensors, mutations and multiple
backward calls, and profile a forward and backward pair with two inputs.

The [row checks](../tests/sums.py) compare each result with a separate
ordered reference, then check against PyTorch's own reduction. They
cover empty rows, cancellation, widened storage and nonuniform seeds.

The optional benchmarks time a clipped update of 4,194,304 binary32
weights against `w - 0.125 * g.clamp(-1, 1)`, and a sum of squares for
a 4,096 by 1,024 binary32 matrix against `x.square().sum(-1)`. They
include Python dispatch, allocation and synchronization at sample
boundaries. They exclude build time, imports and first-use initialization.
Each reported value is the median of eleven samples of eight calls after
two warmup samples.

| Local measurement | Operation | Goo | PyTorch eager |
| --- | --- | ---: | ---: |
| Ryzen 9 5900X, one CPU thread | Clipped update | 3.7953 ms | 29.3884 ms |
| NVIDIA RTX 3080 Ti | Clipped update | 0.1059 ms | 0.1736 ms |
| Ryzen 9 5900X, one CPU thread | Row sums of squares | 1.0291 ms | 2.2601 ms |
| NVIDIA RTX 3080 Ti | Row sums of squares | 0.0363 ms | 0.0680 ms |

These measurements use Clang 23.1.5 and CPython 3.14.10. The eager
expressions materialize intermediate tensors. These are single-operation
measurements. The [transformer benchmark](../workloads/byte_lm/README.md#verify-against-pytorch)
measures a full step including AdamW. Neither comparison uses compiled
PyTorch or multi-threaded CPU execution.
