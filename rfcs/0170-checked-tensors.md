# RFC 0170 · Checked PyTorch tensors in Goo

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Local dependencies](0020-local-dependencies.md), [Python objects](0141-python-imports.md), [typed bindings](0165-typed-python-bindings.md), [byte windows](0168-byte-windows.md)

## Problem

Two `PyObject` parameters can describe token IDs and model weights
equally well to the Goo compiler. Passing one where the other is needed
can fail deep in training. An import alias alone cannot check that a
value is a tensor or that two batches have compatible dimensions.

Give Goo callers a way to check a Python value at the boundary, return
a useful error to the caller and keep the element type distinct inside
Goo. Checking must preserve views, storage and PyTorch's gradient history.

## Guide

Declare a local dependency named `tensors` on `packages/tensors`.
Use the path relative to the importing manifest. From a package under
`workloads` the declaration is as follows.

```toml
[dependencies]
tensors = { path = "../../packages/tensors" }
```

Check the element type first. Then require a matrix with a variable
number of rows and four columns.

```rust
use python::{PyObject, torch};
use tensors::torch::{Tensor, Int64, TensorError, int64};

fn tokens(data: PyObject) -> Result<Tensor<Int64>, TensorError> {
  int64(data)?.require_shape([-1n, 4n])
}

fn first(ids: Tensor<Int64>) -> int {
  int(ids.raw[0][0].item())
}

fn main() {
  let data = torch::arange(12).view(3, 4);
  match tokens(data) {
    Result::Ok(ids) => println(ids.shape(), ids.device(), first(ids)),
    Result::Err(error) => println(error),
  };
  println(tokens(data.float()).is_err(), tokens(data.t()).is_err());
}
```

```text
[3, 4] cpu 0
true true
```

Passing a successfully checked `Tensor<Float32>` to `first` fails
the Goo type check. The function requires `Tensor<Int64>`. If the source
tensor is wrong, handle the error or request an explicit conversion
in PyTorch before checking again.

## Rules

- Implement `tensors` as an ordinary opt-in Goo package. Import its
  `torch` module through lexical `use` declarations. Keep the bundled
  `std` independent of Python. The dependency requires a Python host
  and PyTorch at run time. No new compiler intrinsic or syntax.
- The `torch` module declares `Tensor<D>` with a `raw: PyObject` field
  and distinct element marker types. The following functions return
  `Result<Tensor<D>, TensorError>`.

  | Constructor | Element marker |
  | --- | --- |
  | `uint8(value)` | `UInt8` |
  | `int32(value)` | `Int32` |
  | `int64(value)` | `Int64` |
  | `float16(value)` | `Float16` |
  | `bfloat16(value)` | `BFloat16` |
  | `float32(value)` | `Float32` |
  | `float64(value)` | `Float64` |
  | `boolean(value)` | `Bool` |

- Require a PyTorch tensor, including a parameter or a view. Reject
  nested tensors and non-strided layouts. Compare the dtype with the
  requested PyTorch dtype. A metadata check does not read data, cast,
  clone, detach, change device or require contiguous storage.
- Use `shape() -> [int]` for the current dimensions and
  `device() -> str` for the current PyTorch device spelling. A scalar
  has shape `[]`. Preserve zero extents and dimensions wider than
  `i32`. Query metadata on each call.
- The following checks return `Result<Self, TensorError>` and preserve
  the original object on success.
  - `require_shape(expected: [int])` matches the rank and each
    dimension. Each `-1` independently matches any nonnegative extent.
    Zero requires an empty dimension. Reject smaller negative entries.
  - `require_device(expected: str)` compares the full device spelling.
    For example, `"cuda:1"` requires that exact device.
  - `require_contiguous()` checks the ordinary contiguous layout.
- Report `NotTensor`, `Layout(str)`, `DType(str, str)`,
  `Dimension(i32, int)`, `Shape([int], [int])`, `Device(str, str)`
  or `NotContiguous`. Paired values give expected then actual data.
  A bad dimension reports its zero-based index and value. Exceptions
  raised by custom Python metadata methods continue to propagate.
- Validate training inputs with these operations at a batch boundary.
  Keep the existing public Python functions and tensor return types.
  An overlapping unfolded tensor is a valid model input.

## Alternatives and costs

A compiler tensor type could carry shapes in signatures. It would
require new rules for dynamic dimensions, devices, external libraries
and runtime checks. A Goo package can establish useful dtype checks
now, using ordinary generics and recoverable errors. Metadata calls
have a cost. Check batch boundaries and avoid per-element checks.

## Compatibility

The wrapper is a public Goo record. Its type parameter records the
check made by the constructor. Manually constructing a record bypasses
the check. Python callers can also mutate a tensor after validation.
Repeat checks after such mutations. Keep host entry points in terms
of `PyObject` and unwrap `raw` at the Python boundary. Existing
extension and portable target ABIs are unchanged.

## Verification

Run the guide and reject mismatched marker types. Check file and
declaration order, aliases, type errors, absent imports and portable
targets. Verify exact dtypes, parameters, gradients, views, scalar,
empty and large dimensions, invalid layouts, devices and live metadata
on bytecode and native hosts with PyTorch. Exercise the training
reference and compare earlier artifacts.

## Open questions

Symbolic shape constraints, private construction and other tensor
libraries can be evaluated independently.

## Decision and evidence

Implemented as an ordinary [local dependency](../packages/tensors/README.md).
Generic markers distinguish dtypes in signatures without adding a
Python dependency to the standard library. The
[trainer](../workloads/byte_lm/src/batches.goo) checks the fixed
probe and labels before updating model weights.

[CLI tests](../tests/cli/tensors.rs) check lexical scope, rejected
arguments, target diagnostics, declaration order and calls from Python.
The [package tests](../packages/tensors/src/checks.goo) cover the
eight dtypes, dimensions beyond `i32`, metadata changes, parameters,
views, gradients and invalid values. They passed on bytecode and native
Linux with PyTorch on CPU. Python callers also kept the same view and
gradient history through both a bytecode library and an extension.
FP32 and BF16 training matched the existing PyTorch reference.
