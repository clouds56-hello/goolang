# RFC 0182 · Gradient accumulation within a training batch

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Training state](0171-training-state.md), [token loss](0175-token-loss-layout.md), [training windows](0181-training-windows.md)

## Problem

The vocabulary projection of a model with 32,768 classes produces
128 MiB of FP32 scores for 16 sequences of length 64. Backward needs
additional memory. A project can reduce the size of each update,
which changes data selection and the optimizer trajectory. It can
also keep the same examples and process a few rows at a time.

## Guide

From the checkout, train for three updates of ten rows of 32 tokens.
Set a limit of four rows per forward pass. Keep the same settings
on restart.

```sh
export GOO_BATCH_SIZE=10 GOO_CONTEXT=32 GOO_MICRO_BATCH_SIZE=4
export GOO_CORPUS=docs/targets.md GOO_EVAL_CORPUS=docs/macros.md
GOO_STEPS=3 GOO_SAVE_STATE=small.pt goo run workloads/byte_lm -t python
GOO_STEPS=2 GOO_RESUME=small.pt goo run workloads/byte_lm -t native
```

Each update uses 4, 4 and 2 rows in order. The first run saves step 3.
The second resumes there and reaches step 5. A limit of 12 exceeds
the ten-row batch. Set it to at most ten or remove the variable.

An [installed module](../workloads/byte_lm/README.md#run-from-a-python-environment)
can apply the same limit to an existing model.

```python
import torch
import byte_lm

model = byte_lm.create_model("cpu")
optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
rows = byte_lm.byte_sequences(bytes(range(26)), "cpu")
byte_lm.set_micro_batch_size(model, 4)
loss = byte_lm.train_step(model, optimizer, rows[:, :-1], rows[:, 1:])
assert loss.ndim == 0 and not loss.requires_grad
assert all(state["step"].item() == 1 for state in optimizer.state.values())
byte_lm.set_micro_batch_size(model, 0)
```

## Rules

- `GOO_MICRO_BATCH_SIZE` limits rows per forward and backward pass.
  Use unsigned decimal digits in `1..=GOO_BATCH_SIZE`. Default to the
  full batch. In the Python API, `set_micro_batch_size(model, rows)`
  accepts integers from 1 to 4096 and accepts zero to remove the
  limit. This setting controls updates. Keep `logits`, `loss_for`
  and explicit evaluation calls independent of it.
- Sample one batch exactly as before. Clear gradients once. If the
  batch fits, use the existing mean-loss path. Otherwise split the
  rows in order, without changing context, omitting a remainder or
  padding. Pass all rows through the same model parameters.
- Accumulate the gradient of the mean loss over all valid token
  labels in the actual batch. Use a sum for each piece and divide by
  the global number of valid labels. Count labels on the device.
  Match [PyTorch cross entropy](https://docs.pytorch.org/docs/2.15/generated/torch.nn.CrossEntropyLoss.html)
  with integer class indices, including its ignored index of `-100`.
  An entirely ignored piece within a valid batch contributes zero.
  An entirely ignored batch keeps PyTorch's NaN mean and zero loss
  gradients. The corpus sampler always supplies valid IDs.
- Run [backward](https://docs.pytorch.org/docs/2.15/generated/torch.Tensor.backward.html)
  for each piece outside autocast before starting the next forward.
  Keep only a detached running loss and the accumulated gradients.
  Call AdamW once, or clip each parameter gradient once after
  [accumulation](https://docs.pytorch.org/docs/2.15/notes/amp_examples.html#gradient-accumulation)
  and run one clipped SGD update. A backward failure stops before the
  optimizer step. The next training call clears any partial gradients.
- Use the same limit for the trainer's fixed probe and validation
  batches. Score all validation labels exactly once as before. Keep
  timing, sampling, shuffle groups, reports, intervals and checkpoints
  tied to complete optimizer updates. Fixed-shape random samples can
  still use CUDA graph replay. Keep data-dependent scalars on device
  during the captured update.
- Record the limit in restart settings only when smaller than the full
  batch. Require the same resolved limit on restart. Checkpoint after
  a completed update so partial gradients never need serialization.

## Alternatives and costs

Accumulating a fixed number of consecutive sampler batches can cross
a file boundary or change how short batches are combined. Splitting
one selected batch keeps its data and step counts stable. A mean of
piece means gives incorrect weights to a short piece or one with more
ignored targets. The weighted scheme needs extra operations. Smaller
forwards and more backward calls can also reduce throughput. Floating
point reduction order can change the last digits and subsequent weights.

## Compatibility

Keep the existing defaults, checkpoint keys, training entry points
and tensor layouts. The optional limit affects model training through
Goo bytecode and Linux native hosts with PyTorch. The compiler,
portable standard library, Wasm and standalone kernel ABIs stay the
same. The setting is separate from model dimensions and weight files.

## Verification

Compare losses, gradients and optimizer state against independent
PyTorch calculations for full and split batches. Cover ignored
targets, uneven row counts, a short final update, both loss layouts,
FP32 and BF16, both model variants and both optimizers. Observe actual
forward sizes for training, probes and validation. Test error cleanup,
cross-host restarts, legacy settings, installed clients and malformed
limits. Measure throughput and peak memory in fresh processes.

## Open questions

Distributed reduction and activation checkpointing are separate
projects. The device must still fit the parameters, gradients,
optimizer state, sampled IDs and at least one row of activations.

## Decision and evidence

Implemented [batch loss and gradient accumulation](../workloads/byte_lm/src/accumulation.goo)
with a single optimizer update for each sampled batch.
[PyTorch comparisons](../tests/accumulation.py) cover unequal pieces,
ignored labels, short final batches, interrupted backward work, CPU
FP32 and BF16, both model variants and optimizers, and exact restarts.
The [installed trainer](../tests/wheel_install.py) resumed with all 29
tensors identical to a continuous run. A checkpoint from before this
change produced the previous state after two additional updates.

At 32,768 classes, four rows per pass reduced the
[measured peak CPU memory](../workloads/byte_lm/README.md#measure-microbatch-memory)
by 282.3 MiB on bytecode and 377.6 MiB on native. Throughput ranges
overlapped. At 256 classes the extra passes lowered median throughput
and saved little memory. The full batch remains the default. The
[optional replay tests](../tests/replay.py) need a CUDA device and
could not run on this host.
