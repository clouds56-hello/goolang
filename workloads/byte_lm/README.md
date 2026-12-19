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
| `GOO_OPTIMIZER` | `adamw` | PyTorch AdamW or `clipped_sgd` using Goo kernels |
| `GOO_STEPS` | `64` | Positive number of optimizer updates |
| `GOO_CORPUS` | Embedded lines | Path to a UTF-8 text file with at least 17 encoded bytes |
| `GOO_CHECKPOINT` | Empty | When supplied, write the final model weights to this file, replacing existing contents |

The complete corpus must fit in memory. The checkpoint contains a model
state dictionary. It omits the optimizer and random number generator state.

## Use a Goo optimizer kernel

The optional [clipped SGD step](src/updates.goo) runs one
[Goo kernel](../train_ops/src/updates.goo) per parameter after PyTorch
finishes backpropagation. It clamps each gradient component to the
interval from −1 to 1 and uses a fixed learning rate of 0.1. The
default AdamW path works without the extension.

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
parameter updates. The optional integration test trains on a temporary
UTF-8 corpus, reloads a checkpoint, then compares the compiled module
with a [Python reference](../../tests/byte_lm.py) for three optimizer
steps. It checks logits, losses, gradients and parameters.

```sh
cargo test --locked --test python byte_lm_training -- --ignored --nocapture
GOO_DEVICE=cuda cargo test --locked --test python byte_lm_training -- --ignored --nocapture
```

Set `GOO_TEST_NATIVE=1` on Linux to repeat the same training run as a
native executable. The test compares its loss report and every saved
checkpoint tensor to the bytecode run on the selected device.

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
