# RFC 0215 · Reuse attention keys and values during generation

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Token generation](0186-token-generation.md), [checkpoint vocabularies](0192-checkpoint-vocabulary.md), [causal attention](0212-causal-attention.md)

## Problem

Generating a continuation of a long prompt repeatedly projects
the same tokens. Before the context window moves, causality means
that appending a token cannot change the earlier hidden states.
Reuse those projections within a single request.

## Guide

From a [compiled training module](../workloads/byte_lm/README.md#run-from-a-python-environment),
opt in with `use_cache=True`. This example uses random weights.

```python
import torch
import byte_lm as lm

torch.manual_seed(42)
model = lm.create_transformer(options={"context": 128, "layers": 2})
prompt = torch.arange(64).reshape(1, 64)
ids = lm.generate(model, prompt, max_new_tokens=16, use_cache=True)
assert torch.equal(ids[:, :64], prompt)
assert ids.shape == (1, 80)
data, tokens = lm.generate_bytes(model, b"abc", 8, use_cache=True)
assert data.startswith(b"abc") and len(tokens) == 11
```

On the command line, use `GOO_KV_CACHE=1` with `generate MODEL PROMPT`.
The default is `0`. Reject other settings such as `GOO_KV_CACHE=yes`.

## Rules

- Add a trailing `use_cache: bool = false` to `generate` and
  `generate_bytes`. Keep all previous arguments and defaults.
  The command passes its environment setting through to the same
  implementation. A Python caller supplies a boolean.
- Scope the cache to one generation call. Never attach it to a
  model, write it to a checkpoint or reuse it after an error.
  Keep per-module training flags, gradient state, weights, random
  generators and the caller's prompt intact as in RFC 0186.
- Use the existing path for uncached requests. If no prefix can
  be reused, including zero or one new token or a prompt already
  at least as long as the context, skip allocation.
- During reuse, compute the entire prompt once with causal scaled
  dot product attention. Each layer saves its projected keys and
  values. At subsequent steps compute only the newest position.
  Include that position's own key and value. Supply only initialized
  slots to attention. The new query attends to the entire available
  prefix, so a triangular mask on a single query would be wrong.
  Reuse the feed-forward and normalization operations, including
  tied embeddings, kernel models and adapter projections.
- With prompt length `P`, generation budget `N` and context `C` the
  maximum number of cached positions per row is `min(C, P + N - 1)`.
  Allocate at most two buffers per layer of that capacity times
  batch size and model width. Keep them on the model device. Fill
  slots in place. Leave the original training attention setting
  unchanged even when it uses an explicit mask.
- When the window first moves, all learned absolute position IDs
  change. Recompute that window and each later window starting at
  position zero with the original model. Simply discarding the
  oldest key would keep the wrong positional information.
- Preserve batched sampling, temperature, top-k, stop and padding
  rules, byte and saved byte-pair tokenization, and external IDs.
  The cached path uses the same mathematics as the full forward
  pass. Different operation shapes and attention backends can
  round differently. Compare logits within documented tolerances.
  Fixed CPU test cases should also generate the same IDs. Do not
  assume identical choices for nearly tied scores on every backend.

## Alternatives and costs

Keeping a cache across requests requires explicit invalidation
after changing the prompt, model or adapter. A growing tensor built
with concatenation copies its prefix on each step. A bounded cache
trades predictable storage for fewer projections. Small prompts,
early stops and sliding windows can make it slower than recomputation.

## Compatibility

The optimization is opt-in for the bytecode and native Python hosts.
It introduces no file format, compiler or portable runtime changes.
Use standard Goo model layouts. Hooks that observe layer invocation
counts can see a different number of input positions.

## Verification

Check a separate full-context PyTorch implementation at every step
on batched prompts. Cover both attention settings, multiple layers,
tied embeddings, Goo kernels, stop IDs, seeded sampling, cache and
context boundaries, noncontiguous inputs, error recovery, saved
models, BPE, clean installations and CLI validation. Record the
number of positions processed, live cache storage and timing at
several prompt lengths on a stated host.

## Open questions

Could a model with relative positions use a different window policy?
How should a serving application batch requests of different lengths?

## Decision and evidence

Implemented an optional [per-request cache](../workloads/byte_lm/src/decoding.goo)
on both Python hosts. [Per-step tests](../tests/generation_cache.py)
check positions and storage reuse, compare each logit with independent
full-window PyTorch at `rtol=3e-5` and `atol=3e-6`, and verify cleanup
after failure. All fixed CPU token sequences agreed, including
greedy and seeded sampling, batched stops and saved vocabularies.

At 1,024 prompt tokens and 32 new tokens the
[CPU comparison](../workloads/byte_lm/README.md#compare-complete-requests)
measured 31.3 to 448.4 tokens/s on bytecode and 28.0 to 378.2 on native,
using 2,110 KiB of key and value buffers. The shortest and sliding-window
cases had overlapping timing ranges. The default stays uncached.
