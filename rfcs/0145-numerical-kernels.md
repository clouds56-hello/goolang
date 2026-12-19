# RFC 0145 · Elementwise CPU and CUDA kernels

**Status** Implemented
**Opened** 2026-12-19
**Related work** [Native code](0142-native-aot.md), [Python extensions](0144-python-extensions.md)

## Problem

A training step may spend most of its time in existing tensor libraries.
A custom per-element transformation expressed with several library calls
can allocate intermediates and launch multiple device kernels. A Goo
function should be able to express the calculation once, support an
ordinary scalar reference and compile to one pass over contiguous data.

## Guide

Save as `updates.goo`.

```rust
#[kernel]
pub fn clipped_step(w: float, g: float, rate: float) -> float {
  let clipped = if g > 1.0 { 1.0 } else if g < -1.0 { -1.0 } else { g };
  w - rate * clipped
}

#[test]
fn bounds() {
  assert(clipped_step(1.0, 2.0, 0.25) == 0.75);
  assert(clipped_step(1.0, -0.5, 0.25) == 1.125);
}
```

Use `goo test updates.goo` to test the ordinary Goo function.
Build a Python extension with `goo build updates.goo -t extension -o updates.so`.
On a host with the LLVM NVIDIA backend add `--cuda` for GPU support.

```python
import torch
import updates

weights = torch.tensor([1.0, 2.0, 3.0])
gradients = torch.tensor([2.0, 0.5, -4.0])
out = updates.clipped_step(weights, gradients, 0.25)
torch.testing.assert_close(out, torch.tensor([0.75, 1.875, 3.25]))
```

A declaration such as `#[kernel] pub fn log(x: float) -> float {
println(x); x }` fails the check. Output inside a kernel would have
no defined order between lanes.

## Rules

- Mark a public, package-level, non-generic function with `#[kernel]`.
  Require one to sixteen `float` inputs and a `float` result. Reject
  overloads, defaults and methods. Keep normal name resolution, including
  module boundaries. Check every marked body even when unreachable.
- The initial subset includes floating constants, copies, comparisons,
  local variables, conditionals, addition, subtraction, multiplication,
  negation and absolute value. Allow calls to other marked functions
  without recursion. Reject loops, indirect calls, allocation, side
  effects and operations that may trap such as division. A kernel's
  scalar call retains the existing `float` semantics on every target.
- Also emit native elementwise entry points for contiguous buffers of
  `f16`, `bf16`, `f32` and `f64`. These are storage formats for this
  interface. Use binary64 arithmetic for binary64 data, binary32
  arithmetic for the other formats and rounding to nearest with ties to
  even when storing narrower results. Evaluate in program order with
  floating-point contraction disabled. Broadcast a scalar without
  allocating a tensor. An empty buffer performs no reads or writes.
- A C library exports a `goo_kernel_<name>_<format>` function for each
  format alongside the existing scalar ABI. Take a length, a fresh
  output buffer, an array of input pointers and an array of binary64
  scalars. A null input pointer selects the scalar at that position.
  Use ordinary host symbol escaping. The caller supplies valid buffers.
- A Python extension accepts ordinary scalar calls and PyTorch tensor
  calls. Require dense contiguous tensors of the same shape, dtype and
  device. Preserve shape, device and storage dtype in a new result.
  Accept built-in numeric scalar arguments. Reject tensors requiring
  gradients. Use detached tensors for explicit optimization steps.
  There is no implicit autograd formula for the new operation.
- The CPU path needs no CUDA compiler or libraries. `goo build -t ptx`
  emits LLVM-generated NVIDIA PTX for the public kernels. Require a
  marked export. `goo build -t extension --cuda` embeds this device code
  alongside the CPU implementation. Select the backend from the tensor
  device. CUDA execution uses the device's current PyTorch stream.
  Reject unsupported devices and report errors without silently moving
  data off the accelerator. Keep CPU calls usable on a host without a
  GPU. Aim at NVIDIA compute capability 8.0 and newer initially.

## Alternatives and costs

Expanding ordinary scalar functions automatically would make a small
body edit change the exported ABI. An explicit annotation keeps eligibility
checkable. A separate device language would require another front end.
A pure subset fits the shared IR and lets ordinary Goo tests provide a
reference. The storage precision is selected by the host buffer.
Elementwise execution cannot express reductions or general matrix products.

## Verification

Run the guide on Wasm, CPython and native. Compare C buffers and PyTorch
tensors with independent references on CPU and CUDA, including empty,
unaligned-length and large inputs. Test mixed scalars, all four formats,
non-default streams, exceptional values, errors and hidden copies. Check
for a single launch per invocation, assemble the generated PTX where the
toolchain is available and compare a full training update with PyTorch.
Measure warmed runs separately from compilation and module initialization.

## Open questions

Typed Goo buffers, reductions, custom autograd rules, device-specific
instructions, additional GPU families and multi-device execution need
further design and performance data.

## Decision and evidence

The design discussion prioritized replacing real Python training code
incrementally. Keep scalar behavior available for testing and support
custom optimizer calculations on the original device.

The [checker](../src/check/kernels.rs) and [native emitter](../src/native/kernels.rs)
share the linked scalar operations. [Integration tests](../tests/kernels.rs)
exercise the C interface, PTX output, ordering, diagnostics and training.
The [PyTorch checks](../tests/kernels.py) match all four storage formats
on CPU and CUDA, compare five complete parameter updates and check one
launch on a non-default CUDA stream. The [kernel guide](../docs/kernels.md)
records measurements and limitations.
