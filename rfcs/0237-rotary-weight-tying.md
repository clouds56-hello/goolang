# RFC 0237 · Tied vocabulary weights for the rotary decoder

**Status** Implemented
**Opened** 2026-12-20
**Related work** [shared embeddings](0191-tied-embeddings.md), [rotary decoder](0220-rotary-decoder.md), [projection chunks](0233-chunked-projection-loss.md)

## Problem

A model with 65,536 tokens and width 256 can use 128 MiB for
two FP32 vocabulary matrices alone. Each also has a gradient
and two AdamW moment tensors. Some model families learn one
matrix for both lookup and prediction. They need a single
parameter in training, on disk and after a device move.

## Guide

Using the rotary module from a [local wheel](../workloads/rotary_lm/README.md):

```python
import torch
import rotary_lm

model = rotary_lm.make_decoder(256, tie_embeddings=True)
model = rotary_lm.move_decoder(model, "cpu")
weight = model.tokens.weight
assert weight is model.head.weight
assert sum(p is weight for p in model.parameters()) == 1
ids = torch.tensor([[71, 111, 111]])
model(ids, None).sum().backward()
assert weight.grad is not None
```

For the training command set `GOO_TIE_EMBEDDINGS=1` before the
first step. Resuming with a different choice fails. A snapshot
marked shared with two independent copies of the matrix also
fails, even when its values are equal.

## Rules

- Append `tie_embeddings: bool = false` to `make_decoder` and
  accept `0` (default) and `1` for `GOO_TIE_EMBEDDINGS`.
  Save `tie_embeddings: True` in `model.config` only when
  enabled. Keep existing initialization and snapshot formats for
  independent weights. Tying changes the model being trained.
- Use a single trainable `Parameter` initialized as the bias-free
  output projection. Keep `tokens` an embedding and `head` a
  linear layer, each with its own hooks. Avoid allocating a second
  full vocabulary matrix for a tied decoder. Both gradient paths
  contribute before scaling, clipping and the optimizer step.
- `rotary_lm.move_decoder(model, device)` places a decoder on a
  device and returns it. Restore the shared parameter from the
  output layer, including after assigning tensors to a meta model.
  Use this operation before creating an optimizer. Direct PyTorch
  transformations can replace parameter objects. Detect a broken
  tie at forward or generation time and explain how to restore it.
- Keep both `tokens.weight` and `head.weight` in the state
  dictionary. The two saved views in a tied training snapshot
  must address the same matrix with the same layout. Independent
  weights require separate storage. Validate before restart and
  generation. Count the shared parameter once in AdamW and keep
  both complete and partial restarts reproducible.
- Use the same rules on Goo bytecode and Linux native CPython
  hosts. Portable Wasm packages are unaffected.

## Costs and alternatives

Tying reduces model capacity and couples the gradients of the
two roles. Training can yield different losses. Copying values
after each update would consume the same optimizer memory as two
separate matrices. Comparing only values or storage addresses
would also miss distinct parameters with separate gradients
over one buffer. Keeping an explicit placement function avoids
changing global PyTorch conversion settings or overriding its
private module internals.

## Verification

Compare against separate PyTorch input and output gradients and
against a tied reference, including clipping and AdamW. Verify
object identity after placement, exact restarts in both modes,
grouped attention, BF16, activation replay, chunked loss, cached
generation and invalid snapshots. Measure unique parameter count,
moment storage and file size on a fixed vocabulary and shape.
Run installed clients and keep old snapshots usable.

## Open questions

Would models from other frameworks benefit from a separate
importer for a single vocabulary key?

## Decision and evidence

Implemented [weight tying](../workloads/rotary_lm/src/decoder.goo)
with a metadata-only input layer until the output parameter is
installed. The explicit placement helper restores identity after
a move or an assigning load. The [loader](../workloads/rotary_train/src/validation.goo)
checks actual storage and layout before installing a snapshot.
A direct `assign=True` load can create two parameter objects
sharing storage, so the forward path also checks object identity.

The [sharing tests](../tests/rotary_tying.py) compare separate
input and output gradients with their combined contribution.
The [trainer](../tests/rotary_training.py) and [packed runs](../tests/rotary_tokens.py)
exercise full and partial cross-host restarts, BF16, chunked
projection, grouped heads and activation replay. With 16,384
tokens and width 64, unique parameter count fell from 2,179,392
to 1,130,816. See the [model guide](../workloads/rotary_lm/README.md#share-vocabulary-weights)
for measured moment and file sizes.
