# RFC 0169 · Writable output buffers for Python kernels

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Python extensions](0144-python-extensions.md), [numerical kernels](0145-numerical-kernels.md), [gradients](0146-kernel-gradients.md), [row sums](0147-kernel-sums.md)

## Problem

CPU preprocessing often starts with an array of samples or a memory
view into a batch. A Goo extension already has a compiled CPU loop.
Calling that loop from Python should work directly on contiguous
floating-point buffers. In a long training run callers also want to
reuse the same output storage across many batches.

## Guide

Build the [training operations](../workloads/train_ops/src) on Linux
with `goo build workloads/train_ops -t extension`. Put
`workloads/train_ops/build` on `PYTHONPATH`. With the same CPython
interpreter, run this example using only the standard library and the
compiled module.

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

Passing `out=weights` here raises `ValueError` because that output
would overlap an input. Allocate a second array and swap the two
between iterations. A read-only view works as an input. Supply a
writable array or view for `out`.

## Rules

- On a CPython extension's exported kernel, a single `out=` keyword
  selects the CPU buffer path. Supply all ordinary inputs positionally,
  with the same arity as the Goo declaration. Return the exact output
  object. Reject extra keywords and positional outputs. Passing
  `out=None` also fails.
- Accept at least one input buffer. Other inputs can be buffers or
  exact Python `float` or `int` scalars. Apply the existing scalar
  broadcast and arithmetic rules. All buffer inputs have the same
  element format and shape. No implicit reshaping, coercion or
  broadcasting of dimensions.
- Use the [CPython buffer protocol](https://docs.python.org/3.14/c-api/buffer.html)
  with format, shape and C-contiguous storage. Require aligned elements
  and a matching item size. Allow simple native-endian `e`, `f` and `d`
  for binary16, binary32 and binary64. Accept a single native `@` or
  `=` prefix. Accept `<` on little-endian hosts and `>` on big-endian hosts.
  Reject indirect storage, structured formats, integer elements and
  opposite-endian data. Existing DLPack tensors keep their own rules.
- An elementwise operation writes the input shape and format. A sum
  consumes the last axis and writes the remaining shape. Binary16
  sums produce binary32 results. A vector sum writes a rank-zero
  buffer. A scalar buffer has no axis to sum. Empty rows sum to
  positive zero. Empty outputs are valid.
- Read-only inputs can overlap each other. Disallow any overlap of
  the output byte span with any input. Check format, size, alignment,
  contiguity, shape and overlap before running the CPU loop. Protect
  the byte counts and address calculations against overflow. Validation
  failures leave the destination unchanged.
- Retain each successful export through the call. Release it exactly
  once on every path, including conversion and acquisition errors.
  Access the storage directly. Never save a pointer after release.
  As with the C interface, the caller must prevent conflicting writes
  during execution.
- Use `TypeError` for incompatible arguments or formats and `ValueError`
  for shape, rank, alignment and overlap errors. Propagate failures
  from buffer exporters and scalar conversion, including read-only or
  noncontiguous export failures.
- This path runs the forward CPU computation for ordinary, differentiable
  and reducing kernels. It imports no PyTorch, records no autograd
  history and performs no GPU transfer. A CUDA-enabled extension
  continues to include its CPU kernels.

## Alternatives and costs

Implicit selection for every non-scalar argument could change existing
tensor dispatch. Requiring `out` gives the caller control over the
allocator and the result's Python type. A separate module would need
another namespace and duplicate exported names. Allocating a temporary
for overlapping output would add a hidden copy. Rejecting overlap
preserves the existing native loop's disjoint-output contract.

## Compatibility

Calls without `out` retain scalar and PyTorch behavior, including
differentiation. Ordinary extension functions stay positional.
The Goo language, Wasm, CPython bytecode, native C signatures and PTX
symbols are unchanged. Rebuild a native extension to use the new
[Python keyword entry point](https://docs.python.org/3.14/c-api/structures.html#c.PyCFunctionWithKeywords).

## Verification

Run the guide and compare caller-owned outputs to independent results
on CPython 3.12 through 3.14. Exercise arrays, memoryviews, Python
exporters and NumPy when installed. Check scalar broadcasts, sliced
views, half precision, multiple ranks, empty rows, sums, invalid
formats, alignment, overlapping spans, release on failure and successful
reuse. Run sanitizers, check deterministic emission and repeat scalar,
DLPack, gradient, training and PTX tests.

## Open questions

An in-place API with its own aliasing contract, general strided kernels
and direct buffer inputs to Goo functions can follow separately.

## Decision and evidence

Implemented with an explicit `out` keyword so existing programs keep
their tensor and scalar dispatch. The [extension entry point](../src/native/extension.rs)
selects the [buffer adapter](../src/native/kernels/buffers.c). A
per-call array of export records remains live through validation,
execution and cleanup, including reentrant exporter callbacks.

The [extension checks](../tests/kernels/buffers.rs) ran the guide,
the [Goo update loop](../workloads/buffer_step.goo) and
[exporter tests](../tests/fixtures/kernel_buffers.py) with CPython
3.12 through 3.14. The [NumPy comparisons](../tests/fixtures/numpy_buffers.py)
passed on CPython 3.14. Both fixtures also passed with address and
undefined behavior sanitizers and with the CPU portion of a CUDA-enabled
build. Scalar, PyTorch CPU, training and PTX checks passed. The buffer
path is CPU-only. See the [measurement](../docs/kernels.md#reuse-a-cpu-output-buffer)
for its cost in an update loop.
