# RFC 0147 · Last-axis kernel sums

**Status** Implemented
**Opened** 2026-12-19
**Related work** [Elementwise kernels](0145-numerical-kernels.md), [Kernel gradients](0146-kernel-gradients.md)

## Problem

Normalizing one hidden state requires the sum of its squared components.
An elementwise square followed by a host sum writes and reads a full
intermediate tensor. Keeping the calculation in the kernel also gives
a precise place to choose the accumulator type. For instance, the sum
of 65,536 ones exceeds the largest finite binary16 value.

## Guide

Save this as `norms.goo`. A scalar call computes one contribution to a
sum. A tensor call maps that calculation over the input and sums the
results along the final dimension.

```rust
#[kernel(sum, grad)]
pub fn sum_squares(x: float) -> float {
  x * x
}

#[test]
fn one_row() {
  let values = [3.0, 4.0];
  assert(values.map(sum_squares).sum() == 25.0);
}
```

Run `goo test norms.goo` and build a module with
`goo build norms.goo -t extension -o norms.so`.

```python
import torch
import norms

x = torch.tensor([[3.0, 4.0], [-2.0, 0.0]], requires_grad=True)
sums = norms.sum_squares(x)
torch.testing.assert_close(sums, torch.tensor([25.0, 4.0]))
sums.sum().backward()
torch.testing.assert_close(x.grad, 2 * x)
```

Use `#[kernel(sum)]` when the host passes detached inputs. A rank-zero
tensor has no final dimension, so `norms.sum_squares(torch.tensor(3.0))`
raises `ValueError`. Use a one-element tensor for a one-element row.

## Rules

- `sum` is an option on a public kernel. It can appear on its own or
  with `grad`, in either order, once each. The identifier `sum` still
  follows normal Goo lookup rules. All original kernel restrictions apply.
- The annotation only changes host tensor and buffer entry points.
  Scalar calls on every target, including calls inside another kernel,
  evaluate one copy of the function body. Nested kernel calls introduce
  no hidden reduction or tensor allocation.
- Accept one or more contiguous tensors of rank at least one, with the
  same shape, device and storage format. Built-in numeric scalars
  broadcast over every element. For a shape `[..., width]`, return a
  fresh contiguous tensor of shape `[...]` on that device. A vector gives
  a scalar tensor. Each empty row sums to positive zero. A zero outer
  dimension gives an empty result.
- For binary64 use binary64 throughout. For binary16, bfloat16 and
  binary32 compute the contribution, accumulate and return the sum in
  binary32. Keep intermediates at arithmetic precision through calls.
- Implement an ordered reduction with 32 partial sums per row. Start at
  zero, assigning column `i` to partial sum `i % 32` in increasing column
  order. Combine the upper half into the lower half at distances 16, 8,
  4, 2 and 1. The CPU and CUDA implementations use the same order.
  Floating-point sums can differ from a left fold or a host library's
  reduction. Never merge values from different rows.
- With `grad`, use one upstream derivative per row in the result dtype.
  Each lane multiplies that value by its local derivatives. Return input
  gradients with their original shape and storage type. Reuse the
  [vector-Jacobian product](0146-kernel-gradients.md) entry point with
  group size equal to the row width, or zero for a broadcast seed.
  Skip the product entirely for an empty input.
- For native C and PTX, expose `goo_sum_<name>_<format>`. The suffix
  specifies input storage. Take two unsigned 64-bit counts, rows then
  columns, followed by an output pointer to one accumulator per row.
  Use the original kernel conventions for the remaining arguments.
  A C caller must supply valid, disjoint output storage, with counts
  and allocation sizes representable on the host. Zero rows require no
  buffers. With zero columns only the output buffer is required.
  A PTX host launches a one-dimensional grid with a multiple of 32
  threads per block, one group of 32 consecutive threads per row. Extra
  groups exit without touching memory. The backward grid remains one
  thread per input element.

## Alternatives and costs

A free-standing reduction over the output of an elementwise kernel
would require the intermediate tensor. General associative operators
need rules for identities, ordering and derivatives. A sum covers dot
products, squared errors and normalization with a simple interface.
The ordered tree uses modest fixed storage. A few very long rows may
leave a GPU underused. Widened outputs require more bytes per result
for the two 16-bit formats.

## Compatibility

Existing scalar, pointwise and gradient-only calls and exported symbols
are unchanged. A kernel acquiring the new option has a different buffer
entry point. Callers selecting it must use the two counts, the reduced
output shape and the correct accumulator type.

## Verification

Exercise scalar calls and lexical scope on all program targets. Check
native C and PTX names, widths around warp boundaries, empty inputs,
rank errors, low-precision overflow, cancellation, scalar broadcasts,
and differentiation through helper calls. Compare CPU and CUDA with an
independent ordered reference and with PyTorch. Verify one forward and
one backward launch on a non-default stream. Train a model using the
operation and compare to a host implementation.

## Open questions

Other axes, explicit accumulator types, higher-order gradients and wider
parallel reductions remain candidates for subsequent work.

## Decision and evidence

The training design calls for a first reduction inside a differentiable
model. Use a scalar contribution so the same Goo code remains executable
on every existing program target.

The [row emitter](../src/native/kernels/sum.rs) and [tensor interface](../src/native/kernels/tensors.c)
implement the ordered sum and widened result. The [compiler and host
tests](../tests/kernels/sums.rs) run this guide, exercise [native
buffers](../tests/fixtures/sum_host.c) and inspect the PTX exports.
The [tensor tests](../tests/sums.py) matched an independent ordered
reference and checked gradients on CPU and CUDA in all four storage
formats. The [kernel guide](../docs/kernels.md#verification-and-measurements)
records measurements and commands.

The [byte transformer](../workloads/byte_lm/README.md#train-with-differentiable-goo-kernels)
uses a sum of squares in RMS normalization. Its tests compare model
outputs, gradients and parameter updates against PyTorch on CPU and CUDA.
