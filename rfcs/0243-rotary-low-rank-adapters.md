# RFC 0243 · Train low-rank adapters on a rotary decoder

**Status** Proposed
**Opened** 2026-12-20
**Related work** [rotary decoder](0220-rotary-decoder.md), [chunked projection](0233-chunked-projection-loss.md), [weight transfer](0239-llama-weight-transfer.md), [LoRA](https://arxiv.org/abs/2106.09685)

## Problem

Full fine-tuning allocates gradients and AdamW moments for every
weight. A user moving an existing language model to Goo may have
enough memory to run it but little room for optimizer state. Train
two small factors per selected projection while retaining the
base weights and the existing loader.

## Guide

Install the rotary decoder and epoch wheels. Use a new decoder
as here or start with `rotary_lm.from_llama`.

```python
import torch
import causal_epoch
import rotary_lm

torch.manual_seed(94)
net = rotary_lm.make_decoder(83, width=32, heads=4, kv_heads=2, layers=2)
ids = torch.tensor([[2, 4, 3, 8, 6], [11, 17, 23, 1, 9]])
before = net(ids).detach()
rotary_lm.add_lora(net, rank=4, alpha=8.0)
torch.testing.assert_close(net(ids), before, atol=0, rtol=0)
params = [p for p in net.parameters() if p.requires_grad]
assert sum(p.numel() for p in params) == 896
optimizer = torch.optim.AdamW(params, lr=0.001)
stats = causal_epoch.train_epoch(net, optimizer, [{"input_ids": ids}])
assert stats["tokens"] == 8
plain = rotary_lm.merge_lora(net)
torch.testing.assert_close(plain(ids), net(ids), atol=1e-5, rtol=1e-4)
weights = rotary_lm.llama_state_dict(plain)
```

Choose a positive rank no greater than either dimension of any
selected projection. For example, adapting the vocabulary matrix
with `targets=["head"]` fails. Create a new optimizer after
attaching or merging adapters.

## Rules

- `add_lora(model, rank, alpha=rank, targets=["q_proj", "v_proj"])`
  updates a dense Goo rotary decoder in place and returns it.
  Call before optimization and with no outstanding parameter
  gradients. Reject a second attachment. Validate the settings
  and every selected layer before freezing or registering weights.
  Require a finite positive scale `alpha / rank`.
- Apply the same nonempty, duplicate-free selection in every
  block. Choose from `q_proj`, `k_proj`, `v_proj`, `out_proj`,
  `gate_proj`, `up_proj` and `down_proj`. Preserve grouped KV
  dimensions. Embeddings, normalization and vocabulary projection
  stay frozen, including shared vocabulary weights.
- For a weight of shape `[out, in]`, register trainable parameters
  `lora_a` of shape `[rank, in]` and `lora_b` of shape `[out, rank]`
  on the projection. Use the weight's dtype and device. Sample
  `A` uniformly within `±1 / sqrt(in)` and initialize `B` to zero.
  Compute `x Wᵀ + (x Aᵀ) Bᵀ × (alpha / rank)` on each call. Keep
  the original parameter object. Read the current factors after
  device changes, reloads and activation recomputation.
- Store `lora_rank`, `lora_alpha` and `lora_targets` in the model's
  config and accept these as trailing optional `make_decoder`
  arguments for restoring a full state dictionary. Rank zero in
  the constructor keeps the existing unadapted behavior and
  layout. `add_lora` itself always requires a positive rank.
- `merge_lora(model)` returns an independent dense trainable
  decoder with each selected matrix replaced by
  `W + (alpha / rank) B A`. Perform the merge at least in FP32
  and preserve the original dtype and device. Check for nonfinite
  merged weights. Preserve the root training mode, architecture
  and internal vocabulary sharing. Leave the original model,
  gradients, optimizer and RNG state intact. Require explicit
  merging before dense Llama weight export.
- Keep both CPython hosts and existing PyTorch-only wheel
  dependencies. This interface uses the existing optimizer,
  checkpoint and inference paths. Wasm preprocessing is unchanged.

## Costs and alternatives

A low rank can constrain the range of updates. Retaining frozen
weights and activations still takes memory. Projection hooks add
calls during training and generation. Merging removes that
overhead at the price of another full model. Its arithmetic order
can differ slightly from projecting through two factors.

## Verification

Compare full and chunked training against an independent PyTorch
implementation on both hosts. Include linked weights, grouped
heads, recomputation, frozen gradients, invalid selections,
generation with and without a cache, strict reload, installed
wheels and export. Compare trainable elements and actual AdamW
moment bytes against full fine-tuning and record device coverage.

## Open questions

How should a compact adapter file identify the required base?
Which trainable projections should the command-line workflow use?

## Decision and evidence

Proposed to let the same caller choose the trainable fraction of a
Goo decoder without changing its data pipeline.
