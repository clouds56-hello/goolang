# RFC 0212 · Causal scaled dot product attention

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Activation checkpointing](0198-activation-checkpointing.md), [standalone models](0201-standalone-models.md), [low-rank tuning](0208-low-rank-fine-tuning.md)

## Problem

A causal decoder may use keys up to and including the query's own
position. Building a square attention mask for every sequence takes
memory proportional to the square of the context length. Keeping a
converted mask in each layer for backward can cost much more.
PyTorch accepts a causal flag directly in its scaled dot product
attention operation. Use the existing model parameters to compare
both implementations and keep the same training workflow.

## Guide

Run on CPU with PyTorch. Select `sdpa` when starting the run.

```sh
mkdir -p target/causal
GOO_ATTENTION=sdpa GOO_STEPS=3 GOO_CONTEXT=64 GOO_BATCH_SIZE=2 \
  GOO_SAVE_STATE=target/causal/base.pt goo run workloads/byte_lm -t python
goo run workloads/byte_lm -t native -- export_model target/causal/base.pt target/causal/model.pt
goo run workloads/byte_lm -t python -- generate target/causal/model.pt Goo
```

A Python caller with a compiled training module can select the path
on a new or loaded model.

```python
import torch
import byte_lm as lm

model = lm.create_transformer(options={"context": 256, "layers": 2})
lm.set_attention(model, "sdpa")
ids = torch.arange(256).unsqueeze(0)
assert lm.logits(model, ids).shape == (1, 256, 256)
```

Use `"masked"` to return to the default. To exercise a Goo kernel,
[attach the autograd example](../workloads/byte_lm/README.md#train-with-a-goo-attention-kernel)
to a live model. A pretraining request with
`GOO_ATTENTION=unmasked` fails. Both choices require causality.

## Rules

- Add `GOO_ATTENTION=masked|sdpa` for pretraining and
  `set_attention(model, mode)` for Python and Goo callers. The setting
  belongs to the model. Keep `masked` as the default, including for
  existing files, fresh models and raw weights. Check names exactly.
  Do not change parameter names, initialization order or sharing.
- The default path uses the existing transformer layer and explicit
  upper-triangular mask. The new path must never construct that mask.
  Project the input with the layer's query, key and value weights and
  biases. Split the heads. Use PyTorch scaled dot product attention
  with `is_causal=True`, zero dropout, default scale and no explicit
  mask. Join the heads, apply the output projection, residual and
  first normalization. Apply the existing feed-forward layers,
  activation, residual and final layer normalization. Preserve the
  embedding, final model normalization and output projection.
- Support Goo's standard and kernel variants, tied embeddings,
  multiple layers, mixed precision, smaller batches, recomputation,
  adapter training and evaluation. Keep per-layer checkpoint callbacks
  tied to their own layer, including during delayed backward. Support
  the original Goo layer layout with zero dropout and post-normalization.
  A replacement layer or a hook on the whole encoder layer or its
  attention module need not run through this path. Call the feed-forward
  projections themselves so learned adapter hooks remain active.
- For full sequences, `set_attention(model, "sdpa", kernel=operation)` can
  install a process-local implementation on the model. It receives
  the three packed projection views and a positional causal flag.
  The caller supplies the backward operation through PyTorch autograd.
  Keep the callable through activation recomputation. An omitted
  kernel or `None` clears the override. Reject a non-callable kernel
  or an override with masked attention before changing the model.
  Cached generation keeps the built-in PyTorch calls.
- Save the optional string `attention` with value `"sdpa"` in the
  training settings and standalone model only when selected. Reject
  unknown or malformed values. An exact resume requires the same
  attention setting. Inference, scoring, export and fine-tuning
  inherit the saved setting, including when merging an adapter.
  The pretraining environment variable does not override a loaded
  model. Only the policy is saved. To resume with a custom kernel,
  install the same implementation on the loaded model. Raw weights
  have no settings. Set the path explicitly after loading them.
- On the same host and with the same policy, expect reproducible
  restarts where the underlying operations are deterministic.
  Attention backends can round differently. Compare masked and
  scaled dot product outputs and gradients with stated tolerances.
  Require exactly equal updates against an independent implementation
  of the same operation order on the test CPU.

## Alternatives and costs

A cached triangular mask avoids constructing it repeatedly but
retains its full storage. A new transformer architecture would
confound the effect of changing the attention operation. PyTorch
chooses its backend from the device, inputs and runtime. A fallback
may still materialize a square matrix. Retain the existing path and
measure memory, update cost and numerical agreement on actual data.

## Compatibility

Keep the previous file layout and execution for `masked`. Earlier
standalone readers with strict field checks reject the added field.
Use a current reader for new files. No change to portable programs
or the kernel language is needed.

## Verification

Check both Python hosts, clean installs and standalone programs.
Compare a direct causal implementation and an independent masked
reference on the same weights. Cover prefix isolation, packed
projections, gradients, optimizer state, partial batches, BF16,
checkpointed layers, tied weights, adapter hooks, file validation
and restart. Measure saved storage and wall time at several
sequence lengths with a stated CPU and thread count.

## Open questions

Prompt caching across generation steps and attention across packed
documents need separate lifetime and masking rules.

## Decision and evidence

Implemented [opt-in causal attention](../workloads/byte_lm/src/attention.goo).
The [reference tests](../tests/causal_attention.py) checked suffix
isolation, losses, all gradients, updated parameters and AdamW state
through both Python hosts. The checks include FP32 and BF16, tied
parameters, Goo kernels, activation checkpointing, interruption
during recomputation, generation, adapters, exact CPU restarts
and fresh installations.

At 2,048 tokens per row, the [CPU comparison](../workloads/byte_lm/README.md#measure-attention-memory-and-time)
measured 118.6 MiB of storage retained for backward with masks and
54.6 MiB with SDPA. Throughput improved on this long case. The
shorter runs overlapped, so the masked path remains the default.
Results depend on the host and the attention backend.

The [Byte LM example](../workloads/byte_lm/README.md#train-with-a-goo-attention-kernel)
uses the [Goo tile kernels](0317-pipeline-bounds.md) through this
override. [Training checks](../tests/fixtures/check_transformer_kernels.py)
compare three optimizer updates and exercise activation recomputation.
