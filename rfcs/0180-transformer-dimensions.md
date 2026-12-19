# RFC 0180 · Transformer dimensions

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Training state](0171-training-state.md), [packed token IDs](0174-packed-token-ids.md), [tensor kernel outputs](0178-tensor-kernel-outputs.md)

## Problem

The byte language model can already consume packed tokens and train
with a project vocabulary. Every run still uses one 32-wide transformer
layer. That makes it hard to check the behavior of a stack of causal
layers or estimate the cost of a larger training job.

## Guide

From the checkout, on a CPU with PyTorch installed, run a two-layer
model with 64 hidden components and eight attention heads.

```sh
export GOO_LAYERS=2 GOO_WIDTH=64 GOO_HEADS=8 GOO_FF_WIDTH=192
GOO_STEPS=3 GOO_SAVE_STATE=run.pt goo run workloads/byte_lm -t python
GOO_STEPS=2 GOO_RESUME=run.pt goo run workloads/byte_lm -t native
```

The second run resumes at step 3 and finishes at step 5. Keep all
four settings for both commands. A width of 64 with six heads is
invalid. Choose a divisor such as four or eight.

Use the same configuration with the installed [trainer](../workloads/byte_lm/README.md#run-from-a-python-environment).

```python
import torch
import byte_lm

options = dict(width=64, heads=8, layers=2, ff_width=192)
model = byte_lm.create_transformer("cpu", options)
assert byte_lm.model_config(model) == dict(options, vocab_size=256)
tokens = torch.arange(16).reshape(2, 8)
assert byte_lm.logits(model, tokens).shape == (2, 8, 256)
```

Use `create_kernel_transformer(device, train_ops, options)` to select
the same architecture with Goo's squared ReLU and RMS normalization.

## Rules

- Keep the parameters below independent of sampler, loss layout,
  storage precision, model variant and optimizer. The Python options
  dictionary accepts only these keys with integer values. Defaults
  are local to the call. Constructors do not read the environment.
  Reject unknown keys, boolean and noninteger values, invalid ranges
  and incompatible widths before constructing a model.

| Trainer | Python | Default | Supported values |
| --- | --- | --- | --- |
| `GOO_VOCAB_SIZE` | `vocab_size` | 256 | 2 to 262144 |
| `GOO_WIDTH` | `width` | 32 | 1 to 32768 |
| `GOO_HEADS` | `heads` | 4 | A positive divisor of the width |
| `GOO_LAYERS` | `layers` | 1 | 1 to 256 |
| `GOO_FF_WIDTH` | `ff_width` | Twice the width | 1 to 131072 |

- The limits bound individual settings for this training example.
  Memory for the full combination must fit the selected host and
  device. Preserve the 16-position context and 16-row training batch.
- Each [encoder layer](https://docs.pytorch.org/docs/2.15/generated/torch.nn.TransformerEncoderLayer.html)
  receives the causal mask. Initialize each layer independently with
  zero dropout. Feed the last layer into the final normalization and
  vocabulary projection. Use the actual hidden width in the Goo RMS
  calculation. The attention heads divide the hidden width evenly.
- A one-layer model retains the `layer` key. For larger depths register
  the whole stack as `layers` in a PyTorch
  [ModuleList](https://docs.pytorch.org/docs/2.15/generated/torch.nn.ModuleList.html).
  All parameters participate in optimization, device moves, mode
  changes and serialization. Keep `tokens`, `positions`, `norm` and
  `head`. Return a fresh dictionary with all five resolved dimensions
  from `model_config(model)`.
- Keep weights-only checkpoints as PyTorch state dictionaries. Record
  nondefault dimensions in the full training settings. Require the
  same resolved architecture when resuming, even if only the head
  count differs and every weight has a compatible shape. Preserve
  earlier checkpoints by omitting default settings.

## Alternatives and costs

A few named model sizes would offer shorter commands. Independent
dimensions make it possible to study head count, width and depth in
isolation. The new Python dictionary requires runtime validation and
can grow while the existing positional constructors stay compatible.
The training example still uses an ordinary masked encoder layer
with learned positions. Specialized attention and distributed training
remain separate projects.

## Compatibility

Keep the previous constructors, seeded default weights, public training
functions, checkpoint keys and optimizer order on existing runs. The
new functions work from Goo bytecode and native extensions. The trainer
requires a Python host with PyTorch. Portable preprocessing, Wasm and
the standalone kernel interfaces keep their behavior.

## Verification

Compare the unchanged defaults with a pre-change build and load an old
training state. Test independent layer storage, causal masking and
fresh configuration dictionaries. Compare logits, losses, gradients
and updated parameters with an independent PyTorch implementation in
FP32 and BF16. Exercise both variants, both optimizers, uneven widths,
a larger model, malformed options, partial batches and restarts between
native and CPython. Reject a different head count before loading state.
Check the guide and record the tested hardware.

## Open questions

Context length, batch size, gradient accumulation and multi-device
training need their own sampling and memory checks.

## Decision and evidence

Implemented with independent [dimension validation](../workloads/byte_lm/src/dimensions.goo)
and registered [transformer layers](../workloads/byte_lm/src/model.goo).
A single layer retains its previous name for weight and training state
compatibility. A checkpoint saved before this change at step 3 resumed
on the native host and matched all 18 tensors, optimizer state and
generators of the old five-step run.

[PyTorch tests](../tests/transformer.py) cover both model variants,
optimizers and precisions on bytecode and a Linux x86-64 extension,
including independent layer initialization and incompatible restarts.
A [four-layer CPU training run](../workloads/byte_lm/README.md#choose-transformer-dimensions)
gave the same validation loss on both hosts after 32 updates.
