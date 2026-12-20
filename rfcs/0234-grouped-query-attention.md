# RFC 0234 · Grouped-query attention for the rotary decoder

**Status** Proposed
**Opened** 2026-12-20
**Related work** [rotary decoder](0220-rotary-decoder.md), [rotary generation](0223-rotary-generation.md), [compact attention](0229-compact-rotary-attention.md), [chunked loss](0233-chunked-projection-loss.md)

## Problem

The rotary decoder stores a key and value for every query head
at every retained token. Long prompts, larger batches and more
layers make these buffers expensive. A model trained with fewer
key and value heads can use smaller projections and store each
shared head just once.

## Guide

Build the [rotary module](../workloads/rotary_lm/README.md) for
the CPU or CUDA PyTorch environment used by the caller.

```python
import torch
import rotary_lm

torch.manual_seed(42)
model = rotary_lm.make_decoder(257, width=64, heads=8, kv_heads=2,
  layers=2, ff_width=128, max_length=64)
assert model.blocks[0].q_proj.weight.shape == (64, 64)
assert model.blocks[0].k_proj.weight.shape == (16, 64)
ids = torch.randint(257, (2, 16))
scores = model(ids, attention_mask=None)
assert scores.shape == (2, 16, 257)
cached = rotary_lm.generate(model, ids, max_new_tokens=8)
full = rotary_lm.generate(model, ids, max_new_tokens=8, use_cache=False)
assert torch.equal(cached, full)
```

For the [training command](../workloads/rotary_train/README.md)
use `GOO_HEADS=8 GOO_KV_HEADS=2` with the default width of 64.
A request for three key/value heads with eight query heads fails
before allocating parameters.

## Rules

- Append `kv_heads: int = 0n` to `make_decoder`. Zero or an omitted
  value means one key/value head per query head. Otherwise require
  a positive divisor of `heads`. One means that all queries share a
  single key and value. Keep the existing positive, even query head
  width `D = width / heads` and define `K` as the resolved key/value
  head count.
- Query and output projections keep their existing shape. Each key
  and value projection maps `width` features to `K × D` coordinates.
  Apply rotary positions to queries and keys using width `D`. A key
  and value serve a contiguous group of `heads / K` queries. Keep
  the same causal and padding rules for ordinary training, compact
  batches, chunked loss, prompt prefill and decoding.
- For unequal counts use PyTorch scaled dot product attention with
  `enable_gqa=True` and the original reduced keys and values. Let
  PyTorch choose its available kernel. A fallback may internally
  expand keys or use more scratch storage. Unsupported runtimes
  report their normal Python error. Equal counts retain the old
  call without a new keyword and the old initialization order.
- Each cached layer keeps two tensors of shape
  `[rows, K, capacity, D]`, with the same capacity and lifetime
  as before. Never cache repeated heads. Keep full recomputation
  after evictions, positions, prompt preservation, RNG isolation
  and optional sampling rules. The total buffer size in bytes is
  `2 × layers × rows × K × capacity × D × element_size`.
- Append `kv_heads` to the saved model configuration only for a
  smaller count. `GOO_KV_HEADS` follows the same default and valid
  choices. Resuming training requires the same resolved shape.
  Load the stored count when generating from a checkpoint and
  validate the configuration and parameter shapes. Existing dense
  checkpoints retain their representation. A grouped model has
  different weights and needs its own training or an explicit
  conversion.

## Costs and alternatives

Repeating full-width keys in the model could reuse every attention
backend but would materialize an expanded tensor on each call.
A smaller key/value projection changes model capacity and can
change accuracy. It does not reduce the number of queries.
Performance depends on attention kernel selection, dtype, masks,
prompt length and batch size. Cache bytes alone do not predict
latency or peak memory.

## Verification

Compare grouped models to an independent dense PyTorch reference
that explicitly repeats key and value heads. Check losses, gradients,
updates, mixed precision, prefix masks and compact batches. Inspect
actual cache buffers and their reuse, compare full and incremental
logits through evictions, and verify generation and checkpoint
replay across both hosts. Run wheel clients, the unchanged default
configuration and a cache and throughput profile on CPU and
available CUDA.

## Open questions

When should a future backend explicitly choose a grouped kernel
given the prompt mask and head dimensions?

## Decision and evidence

Proposed for models that can trade key/value capacity for lower
per-request cache memory.
