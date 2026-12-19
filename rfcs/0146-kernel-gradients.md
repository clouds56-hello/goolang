# RFC 0146 · Differentiable elementwise kernels

**Status** Implemented
**Opened** 2026-12-19
**Related work** [Elementwise kernels](0145-numerical-kernels.md), [Python extensions](0144-python-extensions.md)

## Problem

An optimizer can call Goo after backpropagation. An activation in a
transformer runs earlier, when PyTorch still needs a derivative for each
input to propagate the training loss. Rewriting the derivative in a host
language makes it easy to change the forward calculation alone.

## Guide

Save this program as `gates.goo`. Mark a function with `#[kernel(grad)]`
to generate its backward operation as well as the forward operation.

```rust
#[kernel(grad)]
pub fn gated_square(x: float, gain: float) -> float {
  if x > 0.0 { x * x * gain } else { 0.0 }
}

#[test]
fn activation() {
  assert(gated_square(2.0, 0.5) == 2.0);
  assert(gated_square(-2.0, 0.5) == 0.0);
}
```

Run `goo test gates.goo` to check the scalar behavior. Build with
`goo build gates.goo -t extension -o gates.so` and run this Python sample
from the same directory. Add `--cuda` to the build for CUDA tensors.

```python
import torch
import gates

x = torch.tensor([-1.0, 0.0, 2.0], requires_grad=True)
gain = torch.tensor([2.0, 2.0, 0.5], requires_grad=True)
y = gates.gated_square(x, gain)
y.sum().backward()
torch.testing.assert_close(y, torch.tensor([0.0, 0.0, 2.0]))
torch.testing.assert_close(x.grad, torch.tensor([0.0, 0.0, 2.0]))
torch.testing.assert_close(gain.grad, torch.tensor([0.0, 0.0, 4.0]))
```

`#[kernel(grad)] pub fn ratio(x: float) -> float { 1.0 / x }`
fails checking because division can trap. Perform that operation in the
host tensor library.

## Rules

- The `grad` option is explicit and local to a kernel export. It preserves
  RFC 0145's scalar signatures, operations, lexical scope, device formats
  and restrictions. Unknown, empty and repeated options are errors.
  The unannotated `grad` name remains available to ordinary Goo programs.
- Compile a vector-Jacobian product for each input position. Seed the
  scalar result's derivative with the corresponding incoming gradient.
  Propagate through copies, negation, addition, subtraction, multiplication,
  absolute value and direct calls to any checked kernel. Accumulate
  contributions from repeated uses. Follow the branch chosen by the
  primal calculation, including at equality. Comparisons and constants
  contribute zero. Use derivative zero for `abs(0.0)`.
- Use the forward arithmetic precision for the backward calculation.
  Treat storage conversions as the identity when differentiating. Round
  only the final results to the input format. Floating point evaluation
  order may differ from a sequence of host library calls. Gradient
  comparisons assume finite operands and intermediates.
- For a tensor call in a native Python extension, attach a PyTorch
  [autograd function](https://docs.pytorch.org/docs/2.15/notes/extending.html)
  when gradients are enabled and a tensor input requests them. Preserve
  the original tensors through `save_for_backward`, including tensors
  needed for computation whose own gradients are disabled. Save numeric
  scalars separately. Respect version checks for in-place modifications
  and the host's saved-tensor hooks.
- Accept ordinary contiguous tensors and PyTorch parameters in the
  differentiable interface. Inputs must still share a shape, dtype and
  device. A built-in numeric scalar broadcasts and receives no gradient.
  Return one gradient per requested argument. PyTorch combines gradients
  for repeated tensor arguments. Handle empty shapes and non-contiguous
  incoming gradients, including the expanded gradient of a sum.
- Support first-order reverse differentiation. Reject requests to
  construct a graph through backward. Run CPU loops without the GIL
  and CUDA work on the current stream. Generate one backward pass over
  the data regardless of the number of requested gradients. Recompute
  per-element intermediates locally, without saving temporary tensors.
- Expose the compiled product from C libraries and standalone PTX under
  `goo_vjp_<name>_<format>` alongside the existing forward entry points.
  Pass an element count, an upstream buffer and a group size. Each
  consecutive group of elements shares one upstream value. Use one for
  ordinary elementwise gradients and zero for a single broadcast value.
  The CPU signature then takes output pointers, input pointers and
  binary64 scalars in separate arrays. PTX takes an output pointer, input
  pointer and binary64 scalar per argument. Null outputs skip the store.
  The existing buffer validity and disjoint output rules apply.

## Alternatives and costs

Handwritten backward functions allow special numerical formulas, with the
cost of maintaining a second implementation. Running a host expression for
each operation adds dispatch and temporary storage. Compiling a backward
pass from the checked scalar body shares the forward's control flow.
Recomputing intermediates trades arithmetic for less tensor storage.

## Compatibility

Ordinary `#[kernel]` tensor calls still require detached inputs. Scalar
calls on Wasm, CPython and native, and old C and PTX entry points retain
their behavior. Scalar calls in an extension need no PyTorch installation.

## Verification

Run the guide on all program targets and through a Python extension.
Check optional gradients, repeated arguments, overwritten locals, calls,
branches, early returns, zero and nonuniform seeds, model updates, dtype
rounding, unsupported options and recovery after exceptions. Compare
double-precision gradients with finite differences. Test CPU and CUDA
against PyTorch, including non-default streams and device launch counts.
Check the C ABI with a separate host and assemble emitted PTX.

## Open questions

Higher-order derivatives, forward-mode transforms, custom backward rules
and additional arithmetic operations each need their own semantics.

## Decision and evidence

The next training milestone is to run Goo kernels inside a model while
retaining the existing PyTorch training stack. The opt-in annotation
keeps existing optimizer calls and simple scalar tests useful.

The [reverse pass](../src/native/kernels/grad.rs) generates the CPU and
CUDA products. [Integration tests](../tests/kernels/gradients.rs) cover
the guide, diagnostics, portable artifacts, C and PTX exports. The
[PyTorch checks](../tests/gradients.py) passed on CPU and an RTX 3080 Ti
in all four formats. The non-default stream trace showed one forward
launch and one backward launch for two requested gradients, with no
tensor copies. A worker without a current CUDA context exposed a launch
failure during testing. The driver adapter now restores the worker's
context after each such launch.
