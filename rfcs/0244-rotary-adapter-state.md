# RFC 0244 · Save rotary adapters separately from their base

**Status** Implemented
**Opened** 2026-12-20
**Related work** [low-rank projections](0243-rotary-low-rank-adapters.md), [Llama weight transfer](0239-llama-weight-transfer.md)

## Problem

Full state dictionaries include the frozen decoder. Keeping many
small adaptations should require one base and a small file per
run. A shape check alone cannot tell two runs initialized from
different weights apart.

## Guide

Keep the base available separately. Here the example keeps it in
memory. A project using a local Llama checkpoint can call
`from_llama` again to reconstruct it.

```python
from io import BytesIO

import torch
import rotary_lm

torch.manual_seed(243)
model = rotary_lm.make_decoder(83, width=32, heads=4, kv_heads=2)
base = rotary_lm.make_decoder(**model.config)
base.load_state_dict(model.state_dict())
rotary_lm.add_lora(model, rank=4, alpha=8.0)
optimizer = torch.optim.AdamW(p for p in model.parameters() if p.requires_grad)
ids = torch.tensor([[1, 3, 8, 21, 55]])
loss = torch.nn.functional.cross_entropy(model(ids)[:, :-1].squeeze(0), ids[0, 1:])
loss.backward()
optimizer.step()

file = BytesIO()
torch.save(rotary_lm.lora_state_dict(model), file)
file.seek(0)
state = torch.load(file, map_location="cpu", weights_only=True)
restored = rotary_lm.load_lora(base, state)
assert restored is base
torch.testing.assert_close(restored(ids), model(ids), atol=0, rtol=0)
plain = rotary_lm.merge_lora(restored)
```

Calling `load_lora` on a freshly randomized model of the same
dimensions raises `ValueError`. Load only files you trust. A
content digest helps detect accidental mismatches. Anyone who can
modify a file can replace the digest too.

## Rules

- `lora_state_dict(model)` takes an adapted Goo rotary decoder.
  Return an independent dictionary of built-in values and
  detached, dense, contiguous CPU tensors. It contains neither
  the frozen weights nor gradients, optimizer, RNG or input state.
- The exact fields are `format="goo.rotary_lm.lora"`, `version=1`,
  `base_sha256`, `rank`, `alpha`, `targets` and `factors`. Use a
  positive integer rank, floating-point alpha and a list of
  distinct projection names as in RFC 0243. Reject extra fields,
  invalid types and unsupported versions.
- The base fingerprint covers the decoder architecture, dtype,
  byte order and the exact frozen tensor contents in a fixed
  name order. Include normalization epsilon, rotary base, padding
  index, vocabulary sharing and grouped heads. Exclude device,
  context limit, attention compaction and block recomputation.
  Changing any of those execution choices alone leaves the
  underlying projection coordinates unchanged.
- Use the exact native state keys `blocks.I.NAME.lora_a` and
  `blocks.I.NAME.lora_b` in `factors`. Require finite values, the
  original dtype and matching dimensions. Check dense detached
  tensors with private storage, including storage size, offset
  and aliases. Reject missing or unexpected projections.
- `load_lora(model, state)` checks the original dense decoder and
  the entire adapter before attaching. Apply the same conditions
  on the decoder as `add_lora`. On success return that decoder
  with trainable factors copied onto the base device. No factor
  shares storage with the input. Preserve training mode, RNG
  streams and the input dictionary. A validation error leaves
  the original model and its trainable flags intact.
- Both CPython hosts and their wheels support the same dictionary.
  Keep PyTorch as the only required Python package. No Wasm or
  language syntax changes.

## Costs and alternatives

Hashing every base tensor requires a linear scan. A filename can
refer to changed weights, and hashing the original archive would
tie users to the same packaging. Hashing the actual decoder also
works for weights constructed or converted in memory. Full state
dictionaries remain available for all-in-one checkpoints.

## Verification

Round-trip through both hosts and installed wheels. Compare exact
logits, another optimizer step, greedy generation and strict
merged export. Check mixed execution settings, independently
recompute the digest, change one element, inject invalid fields,
corrupt a late factor and check that failed loads leave no hooks
or frozen parameters. Measure serialized sizes and exercise CPU
and available CUDA devices.

## Open questions

How should the command keep optimizer progress while referring
to the base separately? Can it avoid scanning the model again
for every intermediate save?

## Decision and evidence

Implemented in [the adapter reader and writer](../workloads/rotary_lm/src/lora_state.goo).
The [digest](../workloads/rotary_lm/src/base_digest.goo) starts
with sorted compact JSON for the normalized architecture, dtype
and byte order. Each distinct frozen matrix or vector follows in
lexical state-key order, prefixed by its ASCII name and encoded
in contiguous row order. Omit `head.weight` when tied. The
[independent reader](../tests/rotary_adapter_state.py) computes
the same value, including when NumPy is unavailable.

Both CPython hosts passed on CPU and CUDA with cross-host state
transfer. Both installed CPU wheels passed. The same adapter
reproduced the next AdamW step, merged export and generation.
Mismatched base contents, invalid settings, unexpected aliases
and malformed factors failed before installation. The four
release rotary suites passed.

On a four-block model with a shared vocabulary of 16,384 tokens,
[the adapter file](../workloads/rotary_lm/README.md#save-adapters-separately)
took 19,699 bytes including 14,336 bytes of factors. The full
state and configuration used 4,819,009 bytes. [RFC 0245](0245-rotary-adapter-training.md)
addresses saving training progress alongside these factors.
