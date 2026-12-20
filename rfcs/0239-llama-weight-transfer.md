# RFC 0239 · Transfer weights between Python and Goo rotary decoders

**Status** Proposed
**Opened** 2026-12-20
**Related work** [rotary decoder](0220-rotary-decoder.md), [grouped attention](0234-grouped-query-attention.md), [shared embeddings](0237-rotary-weight-tying.md)

## Problem

A Python training project already has weights. A new decoder with
the same dimensions can still compute different outputs if its
normalization epsilon or rotary coordinates differ. A migration
needs a checked conversion in both directions and evidence that
optimization can continue on the transferred parameters.

## Guide

Install the rotary module and use a local
[Transformers LlamaForCausalLM](https://huggingface.co/docs/transformers/model_doc/llama#transformers.LlamaForCausalLM).
This example needs no model download or tokenizer.

```python
import torch
from transformers import LlamaConfig, LlamaForCausalLM
import rotary_lm

torch.manual_seed(57)
config = LlamaConfig(vocab_size=71, hidden_size=32, intermediate_size=75,
  num_hidden_layers=2, num_attention_heads=4, num_key_value_heads=2,
  max_position_embeddings=64)
source = LlamaForCausalLM(config).eval()
net = rotary_lm.from_llama(config.to_dict(), source.state_dict()).eval()
ids = torch.tensor([[2, 9, 8, 12]])
with torch.no_grad():
  expected = source(input_ids=ids, use_cache=False).logits
  torch.testing.assert_close(net(ids), expected, rtol=1e-4, atol=1e-5)
source.load_state_dict(rotary_lm.llama_state_dict(net), strict=True)
```

For example, a config with `attention_bias=True` or a missing
key projection raises `ValueError`. Keep the original Python
configuration to load the exported state. Create a fresh optimizer
after transfer. Optimizer state and data position stay with their
original training systems.

## Rules

- Accept a configuration dictionary and a complete, detached
  PyTorch state dictionary in `rotary_lm.from_llama`. The optional
  `compact_attention` and `checkpoint_blocks` flags select the Goo
  execution path. Return a new training-mode module on the input
  device. Keep the input tensors and random streams intact.
- Support standard dense, full-head rotary attention, including
  grouped keys and values. Require the Llama model type, SiLU,
  bias-free attention and feed-forward projections, zero attention
  dropout, one even head width equal to hidden width divided by
  the query head count, and ordinary causal layers. Reject scaled
  or partial rotary embeddings, sliding attention, quantization
  and incompatible shapes or settings. This is a narrow interface
  for known architecture semantics.
- Preserve normalization epsilon, rotary base and optional padding
  index. Append `rms_norm_eps`, `rope_theta` and `padding_idx` to
  `make_decoder` with defaults `1e-5`, `10000.0` and `-1` (no
  padding index) and record nondefaults in `model.config`. Validate
  finite positive epsilon, finite base at least one and the padding
  index range. A padding index suppresses its lookup gradient.
  Continue to use explicit attention masks for padded sequences.
- Check names, exact dimensions, layout, device, dtype, finite
  values and vocabulary sharing before installation. Support
  unsharded CPU or CUDA tensors of one dtype, FP32, BF16 or FP16.
  Reject unknown keys. In a tied source allow the redundant
  `lm_head.weight` to be absent. If present it must be the same
  matrix view as `model.embed_tokens.weight`. Keep one parameter
  for tied weights. Independent weights have separate storage.
- For each query and key head of width `2d`, interleave rows
  `j` and `d + j` for `0 <= j < d`. Value, attention output and
  feed-forward matrices retain their order. Apply the inverse
  permutation for `rotary_lm.llama_state_dict(model)`. Return both
  vocabulary keys. Copy storage in each direction, preserving
  sharing within the result and isolating it from the source.
- The two CPython hosts continue to require only PyTorch for the
  Goo module. Transformers is an optional client and reference
  dependency. Wasm stays available for independent preprocessing.

## Costs and alternatives

Two independent copies of a model require memory. Construct the
destination on the meta device before assigning the transferred
storage. Sharing buffers across source and destination could save
memory but would couple updates. Matching logits on one position
does not verify rotary layout because the first angle is zero.
Use multi-token sequences and compare updates as well.

## Verification

Run the guide and an independent local Transformers client on
bytecode and native Linux. Compare every tensor after a round trip,
padded and unpadded scores, gradients, one or more optimizer
updates and greedy continuations with and without a cache. Include
grouped and tied layers, padding gradients, nondefault epsilon and
base, malformed states, reduced precision and installed wheels.
Retest existing rotary training and restart paths.

## Open questions

How should future variants describe scaled positions or a head
width independent of hidden width? Which optimizer formats would
be useful to move between systems?

## Decision and evidence

Proposed to transfer a verified subset of rotary model weights
without requiring a second framework in the Goo module.
