# Train a byte-level language model in Goo

This workload runs a small causal transformer on CPU or CUDA. The training
program is written in Goo. It imports PyTorch for tensors, automatic
differentiation and optimization. The default corpus is embedded, so a run
needs no dataset or pretrained weights. The model is deliberately small
enough for a short correctness test.

From the checkout, select a matching CPython environment with PyTorch.
`goo` defaults to bytecode for Python 3.14. Pass `--python-version 3.12` or
`--python-version 3.13` if needed. Use `GOO_PYTHON` to select a specific
interpreter.

```sh
goo run workloads/byte_lm -t python
goo test workloads/byte_lm -t python
GOO_DEVICE=cuda goo run workloads/byte_lm -t python
```

On Linux with Clang and matching CPython development files, use
[native Python hosting](../../docs/native.md#host-python-in-a-native-executable)
to compile the Goo training loop ahead of time. PyTorch still performs
the tensor operations and owns the model parameters.

```sh
goo build workloads/byte_lm -t native -o byte_lm
./byte_lm
GOO_DEVICE=cuda ./byte_lm
goo test workloads/byte_lm -t native
```

The program reports training loss every 16 steps. It compares the same
batch before and after training. This is a check that learning takes
place. The probe comes from the training distribution and gives no
estimate of generalization.

| Environment variable | Default | Effect |
| --- | --- | --- |
| `GOO_DEVICE` | `cpu` | PyTorch device, for example `cuda` |
| `GOO_MODEL` | `default` | GELU and LayerNorm, or `kernel` for squared ReLU and RMSNorm using Goo kernels |
| `GOO_OPTIMIZER` | `adamw` | PyTorch AdamW or `clipped_sgd` using Goo kernels |
| `GOO_STEPS` | `64` | Positive number of optimizer updates |
| `GOO_CORPUS` | Embedded lines | Path to a UTF-8 text file with at least 17 encoded bytes |
| `GOO_CHECKPOINT` | Empty | When supplied, write the final model weights to this file, replacing existing contents |

The complete corpus must fit in memory. The checkpoint contains a model
state dictionary. It omits the optimizer and random number generator state.
Recreate the same model variant when loading the weights. The default
final LayerNorm has a bias, while RMSNorm has only a weight.

## Train with differentiable Goo kernels

The `kernel` model uses [two Goo functions](../train_ops/src/activations.goo)
inside the training graph. The [transformer layer](https://docs.pytorch.org/docs/stable/generated/torch.nn.TransformerEncoderLayer.html)
calls `squared_relu` after the first feed-forward projection. The final
[RMS normalization](https://docs.pytorch.org/docs/main/generated/torch.nn.RMSNorm.html)
uses `sum_squares` to reduce each token's 32 hidden components. Goo
computes the inverse root mean square with PyTorch operations and applies
the trainable weight. Both Goo functions have compiler-generated first-order
derivatives. PyTorch still handles attention, matrix products and the
surrounding gradient graph.

```sh
goo build workloads/train_ops -t extension
export PYTHONPATH="$PWD/workloads/train_ops/build"
GOO_MODEL=kernel goo run workloads/byte_lm -t python
GOO_MODEL=kernel goo run workloads/byte_lm -t native
```

To run on a compatible NVIDIA GPU, rebuild the extension with `--cuda`.
The model and optimizer options are independent.

```sh
goo build workloads/train_ops -t extension --cuda
export PYTHONPATH="$PWD/workloads/train_ops/build"
GOO_DEVICE=cuda GOO_MODEL=kernel goo run workloads/byte_lm -t native
GOO_DEVICE=cuda GOO_MODEL=kernel GOO_OPTIMIZER=clipped_sgd goo run workloads/byte_lm -t native
```

With the embedded corpus and 64 AdamW steps, a local run reduced fixed-batch
loss from 5.8012 to 1.0227 on CPU and from 5.8315 to 0.9756 on CUDA.
The CPU and CUDA samplers draw different batches. On each device the
native executable and CPython bytecode produced identical values for all
17 checkpoint tensors.

## Use a Goo optimizer kernel

The optional [clipped SGD step](src/updates.goo) runs one
[Goo kernel](../train_ops/src/updates.goo) per parameter after PyTorch
finishes backpropagation. It clamps each gradient component to the
interval from −1 to 1 and uses a fixed learning rate of 0.1. The
default model with AdamW works without the extension.

```sh
goo build workloads/train_ops -t extension
export PYTHONPATH="$PWD/workloads/train_ops/build"
GOO_OPTIMIZER=clipped_sgd goo run workloads/byte_lm -t native
```

For CUDA, build the extension with `--cuda` and set `GOO_DEVICE=cuda`
when running. The [kernel guide](../../docs/kernels.md) covers hardware
requirements, precision, profiling and an independent update comparison.

## Follow a batch

- [corpus.goo](src/corpus.goo) turns bytes into token IDs. Overlapping
  rows contain 17 tokens. Each sampled row provides 16 inputs and 16
  labels shifted by one position.
- [model.goo](src/model.goo) adds token and position embeddings, applies
  one four-head transformer layer with a width of 32 and projects to
  256 byte scores. A triangular [attention mask](https://docs.pytorch.org/docs/stable/generated/torch.nn.modules.transformer.Transformer.html)
  prevents a position from seeing a future token. The
  [cross-entropy loss](https://docs.pytorch.org/docs/2.15/generated/torch.nn.CrossEntropyLoss.html)
  receives scores with the class dimension second.
- [main.goo](src/main.goo) samples batches of 16 rows. Each update clears
  gradients, runs the forward pass, backpropagates and calls the selected
  optimizer. The training step returns a detached loss to the reporting loop.

## Verify against PyTorch

The [Goo tests](src/checks.goo) check the target shift, causality and
parameter updates. The optional integration tests train on a temporary
UTF-8 corpus, reload checkpoints and compare the compiled module with a
[PyTorch reference](../../tests/byte_lm.py) for three AdamW steps on
the default model and five on the kernel model. They check logits,
losses, gradients and parameters. The kernel model test builds the
extension in a temporary directory on little-endian Linux.

```sh
cargo test --locked --test python byte_lm_training -- --ignored --nocapture
GOO_DEVICE=cuda cargo test --locked --test python byte_lm_training -- --ignored --nocapture
```

Set `GOO_TEST_NATIVE=1` on Linux to repeat the same training run as a
native executable. The test compares its loss report and every saved
checkpoint tensor to the bytecode run on the selected device.

The reference uses ordinary PyTorch operations and matches the Goo
[addition order](../../docs/kernels.md#sum-over-the-last-dimension)
for AdamW. Small differences in near-zero gradients can cause larger
differences in adaptive updates. The [clipped SGD comparison](../../tests/kernels.py)
uses PyTorch's built-in RMSNorm with its own reduction order. It also
checks every parameter after each of five steps. The optional CUDA
profile checks that each Goo forward and backward kernel ran once.

```sh
GOO_BENCHMARK=1 cargo test --locked --test kernels tensor_kernels -- --ignored --nocapture
GOO_DEVICE=cuda GOO_PROFILE=1 GOO_BENCHMARK=1 cargo test --locked --test kernels tensor_kernels -- --ignored --nocapture
```

The benchmark reuses a 16 by 16 token batch and times clearing gradients,
the forward pass, backpropagation and AdamW using the [kernel measurement
procedure](../../docs/kernels.md#verification-and-measurements). It excludes
sampling and reporting. The eager reference uses the same architecture
with `relu().square()` and PyTorch RMSNorm. In these local measurements
the extra dispatch cost outweighed the benefit of fusing small operations.

| Device | Compiled Goo extension | Eager PyTorch |
| --- | ---: | ---: |
| Ryzen 9 5900X, one CPU thread | 2.9834 ms | 2.7885 ms |
| NVIDIA RTX 3080 Ti | 3.3295 ms | 2.6105 ms |

You can also load the training code into an existing Python process as
a [compiled extension](../../docs/python.md#compile-a-python-extension).
The same reference compares its public entry points with PyTorch.

```sh
goo build workloads/byte_lm -t extension
python3 tests/byte_lm.py workloads/byte_lm/build/byte_lm.so
python3 tests/byte_lm.py workloads/byte_lm/build/byte_lm.so cuda
```

To run just the reference comparison on a compatible host, use the
matching interpreter for the bytecode version.

```sh
goo build workloads/byte_lm -t python
python3 tests/byte_lm.py workloads/byte_lm/build/byte_lm.pyc
```
