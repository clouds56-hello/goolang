# Train a rotary decoder with a Python loader

Use this [Goo model](src/decoder.goo) with a Python data pipeline,
PyTorch autograd and a standard optimizer. The model accepts
`model(input_ids, attention_mask)` or `model(**batch)`. Replace the
model first or pair it with the [Goo training loop](../causal_epoch/README.md).
Both packages need a CPython host with PyTorch. To prepare the data,
train, validate and save a restart from Goo, run the
[training command](../rotary_train/README.md).

## Run a small training job

These commands use CPython 3.14 on Linux and reuse the environment's
PyTorch installation. Select the matching `--python-version` and wheel
filenames on another interpreter.

```sh
cargo build --release --locked
export CUDA_VISIBLE_DEVICES=""
mkdir -p target/rotary
for name in rotary_lm causal_epoch; do
  target/release/goo wheel workloads/$name --out-dir target/rotary
done
python3 -m venv --system-site-packages target/rotary/env
py=target/rotary/env/bin/python
"$py" -I -m pip install --no-index target/rotary/*-cp314-none-any.whl
git show f97736c:docs/targets.md > target/rotary/train.md
git show f97736c:docs/macros.md > target/rotary/held_out.md
for seed in 42 73 107; do
  "$py" -I examples/causal_epoch/host.py --rotary --seed "$seed" target/rotary/train.md target/rotary/held_out.md
done
```

For a [native extension](../../docs/python.md#compile-a-python-extension)
add `-t extension` to both wheel builds. Install the two matching
platform wheels into a fresh environment. On the test machine the
filename suffix was `-cp314-cp314-linux_x86_64.whl`.

The [sample](../../examples/causal_epoch/host.py) uses the same
DataLoader, padding, optimizer and accumulation as the recurrent
example. With `--rotary` it creates a 115,008-parameter Goo decoder.
The four epochs use 28,712 training targets each. Every evaluation
uses 4,868 next-byte targets from a second document. The following
results matched to the displayed precision on both installed hosts
using PyTorch 2.15.0 and one CPU thread.

| Seed | Initial validation loss | Epoch 4 validation loss | Correct after epoch 4 |
| ---: | ---: | ---: | ---: |
| 42 | 5.758929 | 2.878458 | 1,264 |
| 73 | 5.733119 | 2.912390 | 1,199 |
| 107 | 5.775988 | 2.905554 | 1,160 |

Loss is mean cross-entropy in nats per target. This test uses
short windows on two project documents. It shows the training
path works on this data. Assess other domains and longer contexts
on a representative validation set.

## Use the model in an existing client

```python
import torch
import rotary_lm

model = rotary_lm.make_decoder(256, width=64, heads=4, layers=2)
batch = {
  "input_ids": torch.tensor([[1, 2, 3, 4], [0, 6, 7, 8]]),
  "attention_mask": torch.tensor([[1, 1, 1, 1], [0, 1, 1, 1]]),
}
scores = model(**batch)
assert scores.shape == (2, 4, 256)
assert scores[1, 0].count_nonzero().item() == 0
scores[:, -1].sum().backward()
assert model.tokens.weight.grad is not None
```

`make_decoder` requires `vocab_size` of at least two. The defaults
are `width=64`, `heads=4`, `layers=2`, `ff_width=128` and
`max_length=512`. Give each head the same even number of coordinates.
All sizes must be positive. Move the whole module to the chosen
device and dtype before constructing an optimizer. Use the module's
call interface for hooks. The blocks group registered children and
the [Goo code](src/block.goo) calls their projections directly.

- `input_ids` is a dense int64 matrix with positive batch and time
  dimensions. Keep every ID in range, including at padded positions.
  Time includes padding and must fit `max_length`.
- Pass `attention_mask=None` for plain causal attention. For padding
  use a same-shape bool, int32 or int64 matrix of zeros and ones.
  Keep inputs on the model device. A one marks a real token. Rows
  have independent [positions](src/positions.goo) counted from zero.
  The attention mask hides padding and all later keys. Padded logits
  are zero even on a fully padded row.
- The output holds raw next-token scores at every position. The
  [epoch loop](../causal_epoch/README.md#replace-an-epoch) shifts
  labels once and skips a prediction when either endpoint is padded.
  It requires at least one scored target per optimizer update.
- The masked path allocates a dense attention mask of shape
  `[batch, 1, time, time]`. Token and mask checks can synchronize
  the device. Pass `None` when all tokens are valid to use PyTorch's
  causal SDPA path without building that mask.

## Move weights between the two hosts

Construct a fresh decoder with the saved configuration so every
captured projection belongs to the new module. The following
example continues with the FP32 CPU model above.

```python
torch.save({"config": model.config, "weights": model.state_dict()}, "rotary.pt")
data = torch.load("rotary.pt", map_location="cpu", weights_only=True)
restored = rotary_lm.make_decoder(**data["config"])
restored.load_state_dict(data["weights"])
restored.eval()
with torch.no_grad():
  torch.testing.assert_close(restored(**batch), model(**batch))
```

Keep `model.config` and registered child identities intact.
Replacing a captured module or deep-copying the whole model can
leave the callback attached to the old children. To resume training,
also save optimizer, data and random generator state for your
pipeline. The existing [byte trainer](../byte_lm/README.md) has a
separate model architecture and its own file formats.

## Verify on CPU or CUDA

Run the optional checks from the repository root. Use a fresh
shell with a visible GPU for the second command. `GOO_TEST_NATIVE=1`
enables both hosts on supported Linux systems.

```sh
GOO_TEST_NATIVE=1 cargo test --release --locked --test rotary -- --ignored --nocapture --test-threads=1
GOO_DEVICE=cuda GOO_TEST_NATIVE=1 cargo test --release --locked --test rotary -- --ignored --nocapture --test-threads=1
```

The [independent reference](../../tests/rotary_reference.py) removes
padding, evaluates one row at a time, rotates complex numbers and
computes the attention weights explicitly. The [client](../../tests/rotary_decoder.py)
checks future-token isolation, invalid inputs, all-padding gradients,
hooks, state transfer and three AdamW updates with 21 parameter
tensors. After switching hosts in either direction, the fourth update
matched the uninterrupted run exactly on the same device.

| Device | Largest absolute FP32 gradient error | Largest absolute FP64 gradient error | BF16 logits relative error | Largest BF16 gradient relative error |
| --- | ---: | ---: | ---: | ---: |
| CPU | 7.74 × 10⁻⁹ | 1.73 × 10⁻¹⁷ | 0.30% | 0.82% |
| RTX 3080 Ti | 1.12 × 10⁻⁸ | 2.78 × 10⁻¹⁷ | 0.31% | 0.87% |

The first two columns use width 24 and three heads. The last
two compare a width 64 model under BF16 autocast with the FP32
reference on one padded batch. Each relative error divides the
L2 norm of the difference by the reference tensor's L2 norm.
The GPU tests enable deterministic algorithms. These measurements
describe the tested shapes and versions. See
[RFC 0220](../../rfcs/0220-rotary-decoder.md) for the full contract.
