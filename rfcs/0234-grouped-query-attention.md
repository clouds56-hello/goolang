# RFC 0234 · Grouped-query attention for the rotary decoder

**Status** Implemented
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
- By default, for unequal counts use PyTorch scaled dot product attention with
  `enable_gqa=True` and the original reduced keys and values. Let
  PyTorch choose its available kernel. A fallback may internally
  expand keys or use more scratch storage. Unsupported runtimes
  report their normal Python error. Equal counts retain the old
  call without a new keyword and the old initialization order.
- [`set_kernels`](../workloads/rotary_lm/README.md#train-with-goo-kernels)
  replaces the live model's attention and SwiGLU callbacks together.
  A missing callback selects PyTorch. Pass the original compact tensors
  to custom attention for unmasked causal sequences and cache prefill.
  Keep explicit masks and incremental cache reads on PyTorch. SwiGLU
  runs after the two projections for training and decoding. Capture
  the pair for checkpoint recomputation and leave it out of model
  weights and saved settings. Reject non-callables before changing
  either selection. Both hosts use these rules.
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

Which masked layouts can use a grouped kernel while preserving padding
semantics and avoiding compilation for each incremental key length?

## Decision and evidence

Implemented. Keep the ordinary attention call for equal head
counts. For a smaller valid count, use reduced key and value
projections and request grouped attention directly from PyTorch.
This avoids storing an expanded cache. The [generation tests](../tests/rotary_generation.py)
measured eight distinct buffers for two 1,024-column prompts,
four query heads and four layers. Four, two and one key/value
heads used 4,220, 2,110 and 1,055 KiB on both CPU and CUDA.
The [five-request comparisons](../workloads/rotary_lm/README.md#measure-grouped-caches)
showed no consistent speedup.

An [independent decoder](../tests/rotary_reference.py) repeated
the shared heads explicitly. Bytecode and native tests checked
forward passes, every gradient and three AdamW updates, compact
layouts over 128 padding masks, BF16 against FP32, incremental
logits and evictions. The seeded equal-head model preserved its
state, initialization and configuration. Grouped packed training
with compact attention and chunked loss matched full checkpoint
state across restarts after updates 1 and 5, in FP32 and BF16
on CPU and CUDA. The three rotary integration suites and both
fresh wheel clients passed. The checked Python environment used
PyTorch 2.15.0. Runtime support for grouped attention remains a
requirement for the opt-in path.
