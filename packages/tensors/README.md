# Checked PyTorch tensors

The `tensors` package lets Goo check Python data once and use a
specific element type in subsequent function signatures. The checked
value holds the original PyTorch object. Views keep their strides and
gradient history.

Use a CPython environment with PyTorch. The same package works in
Goo bytecode, a native executable hosting Python and an extension
imported by Python. Add a path relative to your `Goo.toml`. From a
package under `workloads` in this repository the entry is as follows.

```toml
[dependencies]
tensors = { path = "../../packages/tensors" }
```

For example, require a matrix of 64-bit token IDs with four columns.

```rust
use python::PyObject;
use tensors::torch::{Tensor, Int64, TensorError, int64};

fn tokens(data: PyObject) -> Result<Tensor<Int64>, TensorError> {
  int64(data)?.require_shape([-1n, 4n])
}

fn first(ids: Tensor<Int64>) -> int {
  int(ids.raw[0][0].item())
}
```

Pass a `PyObject` at the Python boundary. Match the result of `tokens`
before calling `first` on a **nonempty** batch. Goo rejects a
`Tensor<Float32>` argument to `first` at compile time. Passing a
floating-point tensor to `tokens` instead returns a `DType` error at run
time. The [runnable example](../../workloads/tensor_inputs/src/main.goo)
checks both successful and failed conversions.

```sh
goo run workloads/tensor_inputs -t python
goo run workloads/tensor_inputs -t native
goo test packages/tensors -t python
goo test packages/tensors -t native
```

## Choose an element type

Import the constructor and marker names you need from `tensors::torch`.
Each constructor returns `Result<Tensor<D>, TensorError>`.

| Constructor | Marker `D` | PyTorch dtype |
| --- | --- | --- |
| `uint8` | `UInt8` | `torch.uint8` |
| `int32` | `Int32` | `torch.int32` |
| `int64` | `Int64` | `torch.int64` |
| `float16` | `Float16` | `torch.float16` |
| `bfloat16` | `BFloat16` | `torch.bfloat16` |
| `float32` | `Float32` | `torch.float32` |
| `float64` | `Float64` | `torch.float64` |
| `boolean` | `Bool` | `torch.bool` |

The constructor accepts strided tensors including parameters, views
and noncontiguous storage. It rejects other objects with `NotTensor`,
nested or non-strided tensors with `Layout` and other element types
with `DType(expected, actual)`. Convert explicitly in PyTorch when a
copy, cast or device transfer is intended.

## Check a batch

- `shape()` and `device()` read live metadata. A scalar has shape `[]`.
  Dimensions use Goo `int`.
- `require_shape([2n, -1n])` requires two rows. Each `-1n` accepts
  any extent, including zero. Smaller values return `Dimension(index,
  value)`. A rank or extent mismatch returns `Shape(expected, actual)`.
- `require_device("cuda:0")` checks the complete PyTorch device name
  and reports `Device(expected, actual)` on a mismatch.
- `require_contiguous()` checks default contiguity and reports
  `NotContiguous` on failure.

The three requirements return the original checked value on success.
Chain them with `?`. Each check crosses the Python boundary and the
shape check reads one value per dimension. The
[trainer](../../workloads/byte_lm/src/batches.goo) checks its fixed
input and label pair before the first update. Overlapping windows
are valid there.

Use the constructors to establish the element type. Goo records have
public fields, so direct construction can bypass validation. Repeat
checks after Python code mutates the tensor. These checks validate
metadata only. Check token ranges or numerical values separately.
See [RFC 0170](../../rfcs/0170-checked-tensors.md) for the rules.

## Scope deterministic algorithms

Use the [algorithm scope](src/algorithms.goo) around training when
a PyTorch operation with no deterministic implementation should
raise an error. Both the [byte trainer](../../workloads/byte_lm/README.md#repeat-a-training-run-on-one-device)
and [rotary trainer](../../workloads/rotary_train/README.md) use it.

```rust
use tensors::algorithms::Deterministic;
use python::torch;

fn main() {
  with Deterministic::new(true) {
    assert(bool(torch::are_deterministic_algorithms_enabled()));
    assert(!bool(torch::is_deterministic_algorithms_warn_only_enabled()));
  }
}
```

Each entry saves the current enabled and warning flags. Each exit
restores that pair, even on early return or an exception. A disabled
scope leaves both flags alone. The setting is process-wide. Avoid
overlapping changes from other threads. Set the seed and any required
CUDA environment variables separately. Matching random draws also
depends on the order in which operations consume the generators.

## Restore mixed training modes

A model in training mode may have a frozen submodule in evaluation
mode. Returning the whole model to training would change that child.
[ModuleModes](src/modes.goo) snapshots the flags at `capture` and
restores each one on exit, including after an exception.

```rust
use python::{PyObject, torch};
use tensors::modes::ModuleModes;

fn evaluate(model: PyObject, inputs: PyObject) {
  with torch::no_grad(), ModuleModes::capture(model) {
    model.eval();
    println(model(inputs).shape);
  }
}
```

Install the guard before calling `eval` in case a custom `train`
method raises during the transition. The guard restores the saved
`training` flags directly. Side effects of custom methods and other
settings such as precision or gradient mode require separate scopes.

## Read packed token IDs

Both [training](../../workloads/rotary_train/README.md#train-on-packed-token-ids)
and [byte models](../../workloads/byte_lm/README.md#train-on-packed-token-ids)
use [packed storage](src/packed.goo). `storage(buffer, width)`
reads an aligned nonempty writable CPU buffer of unsigned little-endian
words. Widths 1, 2 and 4 select `uint8`, `uint16` and `uint32`.
The CPU tensor shares storage on little-endian systems. Use
`.long()` before comparing with the model vocabulary. Validate
the ID range before a device transfer. `encode(ids, width)`
returns Python bytes from a one-dimensional tensor of IDs
representable in the requested width. Use `encode_values(values, width)`
with a Python iterable of integers, for example a tokenizer's list
of IDs. Both writers use the same byte order.

## Sample token IDs

[Sampling](src/sampling.goo) is shared by the byte and rotary
decoders. Construct checked options with `Sampling::new(vocab_size,
max_new_tokens, temperature, top_k, seed, stop_id)`. Each call to
`start(prompt)` takes the row count and device from the prompt and
creates a private PyTorch generator. Pass a matrix of scores with
one row per prompt and one column per vocabulary ID to `next`.

```rust
use python::PyObject;
use tensors::sampling::Sampling;

fn pick(ids: PyObject, scores: PyObject) -> Result<PyObject, str> {
  let size = int(scores.size(1));
  let options = Sampling::new(size, 1n, 0.8, 0n, 42n, -1n)?;
  let sampler = options.start(ids);
  let (tokens, _) = sampler.next(scores);
  Result::Ok(tokens)
}
```

Keep the same sampler for each step of a request. The caller owns
the token budget and output buffer. The Boolean returned with the
token vector is true once all rows have generated the stop ID.
With stopping disabled it stays false. The [generation rules](../../rfcs/0225-rotary-sampling.md#rules)
specify FP64 softmax, temperature scaling and the draw order.
