# RFC 0241 · Fine-tune transferred weights with the rotary command

**Status** Implemented
**Opened** 2026-12-20
**Related work** [training command](0222-rotary-training-command.md), [interrupted updates](0227-rotary-update-restarts.md), [packed IDs](0228-rotary-token-ids.md), [weight transfer](0239-llama-weight-transfer.md)

## Problem

A user can already bring a trained decoder into the Python-facing
Goo module. They should also be able to run the training command
with their existing weights, resume after an interruption and
bring the updated weights back to the project that supplied them.

## Guide

Build `workloads/rotary_train` as a native executable and set
`TRAINER` to its absolute path. Run this Python example in an empty
working directory with PyTorch and Transformers. Use a matching
CPython interpreter for the executable.

```python
import os
from pathlib import Path
import struct
import subprocess
import torch
from transformers import LlamaConfig, LlamaForCausalLM

torch.manual_seed(38)
source = LlamaForCausalLM(LlamaConfig(vocab_size=83, hidden_size=32,
  num_attention_heads=4, num_key_value_heads=2, num_hidden_layers=2,
  intermediate_size=75, max_position_embeddings=64))
torch.save({"config": source.config.to_dict(), "model": source.state_dict()}, "initial.pt")
for name, length in [("train.ids", 101), ("valid.ids", 27)]:
  ids = [i % 83 for i in range(length)]
  Path(name).write_bytes(struct.pack(f"<{length}H", *ids))

env = dict(os.environ, GOO_DEVICE="cpu", GOO_SAMPLER="stream", GOO_CONTEXT="8",
  GOO_CORPUS_FORMAT="u16le", GOO_EVAL_FORMAT="u16le", GOO_EPOCHS="1",
  GOO_BATCH_SIZE="2", GOO_ACCUMULATE="2", GOO_LEARNING_RATE="0.0001")
command = [env["TRAINER"], "train.ids", "valid.ids"]
subprocess.run(command, check=True, env=dict(env, GOO_INIT_LLAMA="initial.pt",
  GOO_SAVE_STATE="partial.pt", GOO_MAX_UPDATES="1"))
subprocess.run(command, check=True, env=dict(env, GOO_RESUME="partial.pt",
  GOO_SAVE_STATE="trained.pt"))
subprocess.run([env["TRAINER"], "export_llama", "trained.pt", "updated.pt"], check=True)
weights = torch.load("updated.pt", map_location="cpu", weights_only=True)
source.load_state_dict(weights, strict=True)
```

Keep the tokenizer and original configuration in the Python
project. Use the same token IDs to prepare both datasets. For
example, combining `GOO_INIT_LLAMA` with `GOO_RESUME` fails before
training because only one can supply the initial weights.

## Rules

- Accept `GOO_INIT_LLAMA` as a path to a trusted local PyTorch
  dictionary with exactly `config` and `model`. Read it on CPU
  with [weights-only loading](https://docs.pytorch.org/docs/stable/generated/torch.load.html).
  Reuse RFC 0239 checks, including rotary layout, sharing,
  dtype and finiteness. Start a fresh optimizer with FP32 master
  weights, including for BF16 and FP16 sources. Existing
  BF16 autocast remains available.
- Infer vocabulary, width, heads, KV groups, layers, intermediate
  width and embedding sharing. Explicit architecture settings
  must agree. Keep the training command's size bounds, token
  format and vocabulary checks. Derive epsilon, rotary base and
  lookup padding from the model. Choose `GOO_CONTEXT` up to the
  source's maximum input length minus one, defaulting to the
  smaller of that bound and 64. The trained Goo decoder uses
  `context + 1` columns for training and prompt generation.
- Preserve the original fresh training defaults and checkpoint
  behavior. Record an imported run's origin and actual decoder
  settings. Its complete or partial checkpoint supplies the
  architecture and context for `GOO_RESUME` without needing
  `GOO_INIT_LLAMA` or the initial file. Keep the ordinary checks
  on data, execution settings, optimizer and progress.
- Accept `rotary_train export_llama CHECKPOINT OUTPUT` for partial
  or completed rotary checkpoints. Validate the decoder config
  and weights on CPU, then emit a PyTorch state dictionary in the
  RFC 0239 layout. Include both vocabulary keys. Keep optimizer,
  trainer settings and data progress in the training checkpoint.
  Use the same checked reconstruction for prompt generation.
- Reject aliases among the initialization file, data and checkpoint
  output, including through manifests. Protect the input checkpoint
  against an aliasing export path. Publish via the existing atomic
  replacement helper so a failed export preserves a previous file.
- Run on both CPython hosts. Keep conversion, training and export
  in Goo. The command requires PyTorch. Transformers is only needed
  for clients using it. Wasm preprocessing remains independent.

## Trade-offs

Packed IDs keep tokenizer decisions with the source project.
A full PyTorch weight bundle needs CPU memory during conversion.
A future file interface could read tensors incrementally. The
training checkpoint keeps the effective window, which can be
shorter than the original model's position limit.

## Verification

Run the guide. Compare a fresh optimization run against an
independent loop on the same packed data. Test tied and untied
models, nondefault positions, reduced precision, checkpoint
validation, cross-host restart and generation. Reload the export
strictly with Transformers. Reject unsupported configuration,
conflicting options, file aliases and interrupted writes. Recheck
fresh runs and previous checkpoints.

## Open questions

Which tensor file formats should a future command load directly?
How should the command expose adapter-only training and export?

## Decision and evidence

Implemented [model initialization and export](../workloads/rotary_train/src/initial.goo).
Keep each [run](../workloads/rotary_train/README.md#fine-tune-local-llama-weights)
independent of the source file after the first checkpoint.
Resolve manifests before loading a model so links to input
shards cannot be mistaken for weight bundles.

The [training checks](../tests/rotary_initial.py) covered tied
and untied FP32, BF16 and FP16 sources on CPU and CUDA. A restart
on the other host after two of six steps matched every field of
the uninterrupted run on the same device. Partial and complete
checkpoints produced the expected greedy IDs and exported weights.
Invalid settings, aliased paths and interrupted writes left prior
outputs intact. All four rotary integration suites passed.

The [Transformers test](../tests/llama_fine_tuning.py) ran this
guide and independently trained on the same 100 targets. Strict
reloading succeeded and the largest absolute difference across
21 weight tensors after four updates was 6.29 × 10⁻⁸.

[RFC 0245](0245-rotary-adapter-training.md) adds a separate
adapter checkpoint format. Only that format uses `GOO_INIT_LLAMA`
and `GOO_RESUME` together, since the base stays outside the file.
