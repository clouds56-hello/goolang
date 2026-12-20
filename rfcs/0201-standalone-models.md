# RFC 0201 · Standalone model export

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Training state](0171-training-state.md), [generation](0186-token-generation.md), [model dimensions](0180-transformer-dimensions.md), [tokenizer storage](0192-checkpoint-vocabulary.md)

## Problem

A full restart state includes the optimizer, sampler, random generators
and information about the original training files. A weights file alone
omits the number of attention heads, the tokenizer and other choices
that affect predictions. An existing Python training loop also needs
to save an updated model without pretending that its optimizer and
data cursor are those of an earlier run.

## Guide

Use the model alone for generation or as the starting point for a new
optimizer. Keep the full file when an exact restart is required.

```sh
mkdir -p target/models
export GOO_DEVICE=cpu
GOO_STEPS=8 GOO_SAVE_STATE=target/models/train.pt goo run workloads/byte_lm -t python
goo run workloads/byte_lm -t native -- export_model target/models/train.pt target/models/model.pt
goo run workloads/byte_lm -t python -- generate target/models/model.pt "the sun"
```

A Python caller can also save the model it trained directly.

```python
import torch
import byte_lm as lm

model = lm.create_transformer(options={"context": 8, "tie_embeddings": True})
inputs = torch.tensor([[1, 2, 3]])
model.eval()
expected = lm.logits(model, inputs)
lm.save_model(model, "model.pt")
loaded = lm.load_model("model.pt")
torch.testing.assert_close(lm.logits(loaded, inputs), expected)
assert loaded["tokens"].weight is loaded["head"].weight
```

`GOO_RESUME=model.pt` fails for this file. For fine-tuning, call
`loaded.train()` and create a new optimizer for its parameters.

## Rules

- Add `save_model(model, path, vocab=b"")` and
  `load_model(path, device="cpu")` to `byte_lm`. Save a standalone
  model. Load either a standalone model or a full training checkpoint,
  using a single read. Keep `load_checkpoint` for full checkpoints and
  `load_weights` for raw weights with explicit model options. Generation
  accepts either self-contained file. No change to exact resume.
- Use a PyTorch dictionary with `format="goo.byte_lm"`, `version=1`,
  `variant` (`default` or `kernel`), `dimensions` and `weights`.
  Include the optional `bpe_vocab` only for a fitted vocabulary.
  Store all seven resolved dimensions and flags explicitly, including
  `context` and `tie_embeddings`. Keep this version independent of the
  training-state version. Reject unknown fields or versions, missing
  settings, wrong types, invalid ranges, unsupported variants, weight
  names, shapes, dtypes or sharing that disagree with the architecture.
- Export the supplied Goo architecture and current float32 model
  parameters. Write plain compact CPU tensors. Preserve a single
  backing storage for tied weights. Omit optimizer state, gradients,
  modes, custom hooks, training policies, probes, file paths, validation
  records and random generators. Use supported, unmodified Goo model
  architectures. This format does not describe arbitrary Python code.
- Use the model's saved tokenizer if present. A nonempty explicit
  vocabulary must have the right size and agree with any attached
  vocabulary. Omit it for raw bytes or external tokenizers. External
  tokenizer users must retain their mapping and use token IDs.
- Validate the model and tokenizer before publication. Use the existing
  atomic same-filesystem replacement with restrictive file permissions.
  The Python path is an explicit output and may replace a previous file.
  The command `export_model INPUT OUTPUT` loads on CPU and requires
  distinct source and destination files, including links. Keep one
  writer per path. A failed save leaves an existing output in place.
- Leave the caller's model, training mode, gradients, optimizer and
  random generators unchanged. Restore in evaluation mode on the chosen
  device. Use the existing restricted, memory-mapped PyTorch loader and
  only trusted sources. Kernel models still require `train_ops`.

## Alternatives and costs

Using full checkpoints everywhere makes transfer larger and carries
training-specific metadata. A pair of separate files could get out
of sync. Reusing the framework's tensor serialization preserves dtype
and shared storage and requires PyTorch for loading. Producing a compact
CPU copy can temporarily cost another set of weights in host memory.

## Compatibility

This adds Python and command line entry points to the bytecode and
hosted native Linux workload. Existing checkpoints, raw weights,
portable data preparation, generated token formats and Wasm are
unchanged. No automatic execution of a saved module or training code.

## Verification

Compare outputs and generation before and after export, with and without
a saved tokenizer and tied parameters. Check both model variants on
both hosts. Exercise malformed data, failed replacement, aliases,
cross-host reload, training after reload, a new installation and
generation after deleting the original inputs. Measure the file sizes
of weights, a full AdamW restart state and its standalone model.

## Open questions

Other serialization formats, quantization and architecture extensions
have separate interoperability and numerical requirements.

## Decision and evidence

Implemented [standalone models](../workloads/byte_lm/src/standalone.goo)
and shared the loader and tokenizer checks with existing checkpoints.
[Cross-host tests](../tests/standalone_model.py) compare live training
state, gradients, random generators, compact storage, exact outputs,
fresh optimizer updates and failed writes. Both variants and tied
parameters passed on CPU. After removing the original inputs and
training state, bytecode and native generation still agreed. The
[installation checks](../tests/wheel_install.py) cover the command
and Python calls.

In the [four-layer run](../workloads/byte_lm/README.md#export-a-standalone-model)
the standalone model took 2,413,453 bytes and the full AdamW state
took 7,265,894 bytes. Use a full state for exact restart. The standalone
file still depends on PyTorch and, for the kernel variant, `train_ops`.
