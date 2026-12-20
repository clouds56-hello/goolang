# RFC 0191 · Shared token embeddings

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Dimensions](0180-transformer-dimensions.md), [training state](0171-training-state.md), [generation](0186-token-generation.md)

## Problem

At 32,768 tokens and width 256, the token embedding and prediction
head each store 8,388,608 coefficients. Sharing these matrices saves
one 32 MiB allocation in FP32, plus the corresponding gradient and
optimizer moments. A copy of the values would drift during training.
Two parameters over the same memory could update the weights twice.

## Guide

On a host with PyTorch, train and resume with the same option.

```sh
GOO_TIE_EMBEDDINGS=1 GOO_STEPS=3 GOO_SAVE_STATE=tied.pt goo run workloads/byte_lm -t python
GOO_TIE_EMBEDDINGS=1 GOO_STEPS=2 GOO_RESUME=tied.pt GOO_SAVE_STATE=tied.pt goo run workloads/byte_lm -t native
goo run workloads/byte_lm -t python -- generate tied.pt "the sun"
```

A Python project can opt in on construction and carry the setting
through a weights-only import.

```python
import torch
import byte_lm

model = byte_lm.create_transformer(options={"vocab_size": 512, "tie_embeddings": True})
weight = model["tokens"].weight
assert weight is model["head"].weight
assert sum(p is weight for p in model.parameters()) == 1
options = byte_lm.model_config(model)
assert options["tie_embeddings"] is True
torch.save(model.state_dict(), "shared.pt")
loaded = byte_lm.load_weights("shared.pt", options=options)
assert loaded["tokens"].weight is loaded["head"].weight
```

Use a Boolean in the dictionary. Passing `{"tie_embeddings": 1}`
is an error. The CLI uses `0` and `1`. A restart with a different
setting fails. Loading a complete checkpoint for generation uses
the saved setting automatically.

## Rules

- Support `GOO_TIE_EMBEDDINGS` (default `0`) in the trainer, and
  `tie_embeddings` (default `False`) in the existing options for both
  transformer constructors. Reject other values before allocating
  model tensors. Keep the default constructors and their random
  initialization order unchanged.
- Use one `nn.Parameter` with shape `[vocab_size, width]` for token
  lookup and the output projection. Retain a separate prediction
  bias, positions and all layer parameters. Start the shared weight
  with the linear layer's initialization. A placeholder embedding
  on the meta device avoids a second full allocation. Preserve the
  shared object when moving a newly built or loaded model to the
  requested device. Return the model ready for optimizer setup.
- PyTorch combines the two gradient paths. Both AdamW and Goo's
  clipped SGD must visit the shared parameter once, including with
  microbatches. Retain both state dictionary keys, `tokens.weight`
  and `head.weight`, over the same tensor storage. A caller should
  use `model.parameters()` for training.
- Record `tie_embeddings: True` only for a shared model in
  `model_config` and checkpoint settings. Existing model dictionaries
  and training states without the field continue to describe separate
  parameters. Match the training configuration when resuming.
- For a shared model, require matching shape, dtype, data address
  and strides for the two saved tensors. Reject independent copies,
  even with equal current values. For separate weights, reject two
  matrices starting at the same data address. Check before assigning
  weights. A weights-only client supplies the same options used for
  creation. A full checkpoint carries them. After assignment, restore
  parameter identity even when the loader wraps each key separately.
  Continue to require trusted input files.

## Alternatives and costs

Input and output weights can learn different representations when
kept separate. Sharing changes the optimization problem and the
random draws at initialization. It also requires the two widths to
match. Keep separate weights as the default. Sharing reduces static
parameter and optimizer storage. Full-vocabulary logits, attention
activations and other tensors can still dominate peak memory.

## Compatibility

No new compiler, kernel, tokenizer or portable file format. Use the
same training workload with CPython bytecode, hosted native Linux
and the Python modules. Older trainers should reject the additional
setting on a shared training restart. Programs copying individual
tensors into a new file should preserve storage sharing or use the
original state dictionary directly.

## Verification

Compare both model variants against an independent PyTorch model.
Check gradients from each use, optimizer state, raw and full reload,
greedy generation and exact interrupted runs with different hosts.
Reject malformed settings, wrong aliases and unequal weights. Run
the installed-wheel client and keep coverage of older unshared
models. Measure allocation and CPU peak memory at different
vocabularies and disclose device limits.

## Open questions

Choosing an initialization or sharing policy for larger trained
models requires a separate evaluation on representative data.

## Decision and evidence

Implemented opt-in sharing. The [placement and reload checks](../workloads/byte_lm/src/embedding.goo)
preserve a single trainable parameter after loading and device
placement. The [training tests](../tests/transformer.py) compared
both models and optimizers with independent PyTorch computations,
including BF16, microbatches and the sum of the two gradient paths.
They also checked exact cross-host restarts, old states and rejection
of incorrect flags, independent copies and mismatched strides.
[Installed clients](../tests/wheel_install.py) checked object identity
before and after reloading weights.

At width 256 with 32,768 entries, the
[CPU runs](../workloads/byte_lm/README.md#measure-sharing-costs)
saved 128 MiB in live weights, gradients and AdamW moments. The
measured peak changes were within 2 MiB of that saving. With
512 entries the savings were too small to distinguish reliably
in process peaks. Keep separate initialization as the default.
No GPU timing or quality conclusion follows from this measurement.
