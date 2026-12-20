# RFC 0245 · Resume adapter training from the rotary command

**Status** Implemented
**Opened** 2026-12-20
**Related work** [warm starts](0241-rotary-fine-tuning.md), [rotary LoRA](0243-rotary-low-rank-adapters.md), [compact adapter state](0244-rotary-adapter-state.md)

## Problem

Writing the same frozen decoder after every few updates wastes
storage and bandwidth. A compact adapter is enough to run the
adapted model, but exact continuation also requires optimizer
moments, random streams and a position in the input.

## Guide

Build the native `workloads/rotary_train` command. Set `TRAINER` to
its absolute path. Run this example in an empty directory with the
same CPython interpreter, PyTorch and Transformers.

```python
import os
from pathlib import Path
import struct
import subprocess
import torch
from transformers import LlamaConfig, LlamaForCausalLM

torch.manual_seed(42)
source = LlamaForCausalLM(LlamaConfig(vocab_size=83, hidden_size=32,
  num_attention_heads=4, num_key_value_heads=2, num_hidden_layers=2,
  tie_word_embeddings=True, intermediate_size=75, max_position_embeddings=64))
torch.save({"config": source.config.to_dict(), "model": source.state_dict()}, "initial.pt")
for name, length in [("train.ids", 101), ("valid.ids", 27)]:
  ids = [i % 83 for i in range(length)]
  Path(name).write_bytes(struct.pack(f"<{length}H", *ids))

env = dict(os.environ, GOO_DEVICE="cpu", GOO_INIT_LLAMA="initial.pt", GOO_CONTEXT="8",
  GOO_SAMPLER="shuffle", GOO_CORPUS_FORMAT="u16le", GOO_EVAL_FORMAT="u16le",
  GOO_EPOCHS="1", GOO_BATCH_SIZE="2", GOO_ACCUMULATE="2", GOO_LORA_RANK="4",
  GOO_LORA_ALPHA="8", GOO_SAVE_STATE="run.pt", GOO_LEARNING_RATE="0.0001")
command = [env["TRAINER"], "train.ids", "valid.ids"]
subprocess.run(command, check=True, env=dict(env, GOO_MAX_UPDATES="1"))
subprocess.run(command, check=True, env=dict(env, GOO_RESUME="run.pt"))
for action, path in [("export_lora", "adapter.pt"), ("export_llama", "updated.pt")]:
  subprocess.run([env["TRAINER"], action, "run.pt", path], env=env, check=True)
adapter = torch.load("adapter.pt", map_location="cpu", weights_only=True)
assert len(adapter["factors"]) == 8
weights = torch.load("updated.pt", map_location="cpu", weights_only=True)
source.load_state_dict(weights, strict=True)
```

Keep the original bundle as long as you need the checkpoint.
Pointing `GOO_INIT_LLAMA` at a different model of the same size
must fail before any output is replaced.

## Rules

- Start from a trusted local Llama bundle with `GOO_INIT_LLAMA`.
  Positive `GOO_LORA_RANK` freezes the imported FP32 parameters.
  `GOO_LORA_ALPHA` defaults to the rank. `GOO_LORA_TARGETS` is
  a comma-separated list of projection names, default `q_proj,v_proj`.
  Apply RFC 0243 validation. Reject adapter settings without
  a base or rank. Zero rank with no adapter options preserves
  normal dense training.
- Seed initialization on CPU before the move to the training
  device. Optimize only the registered trainable factors, in
  parameter order. Reuse all existing batching, evaluation,
  mixed precision, gradient clipping and accumulation rules.
- Use `format="goo.rotary_train.lora"` for adapter checkpoints.
  Keep versions 1 and 2 for completed and partial progress.
  Store RFC 0244 state under `adapter` in place of `model`. Keep
  settings, optimizer, RNG and progress. Never serialize the
  base or its path in the checkpoint. Reuse the checked digest
  while this command owns the frozen weights.
- An adapter restart needs `GOO_RESUME` and `GOO_INIT_LLAMA`.
  Check the compact state against the supplied base. Infer the
  adapter settings from the saved run and reject conflicting
  options. Validate progress, settings and factor moments before
  continuing. The original dense checkpoint format still resumes
  without an initial bundle and rejects combining both paths.
- With the same base, generation from either partial or complete
  adapter checkpoints uses the trained factors. `export_lora
  CHECKPOINT OUTPUT` writes just the RFC 0244 dictionary.
  `export_llama CHECKPOINT OUTPUT` merges a separate dense decoder
  for strict Python loading. Validate model state for inference
  and export independently of optimizer and input progress.
- Protect the base, prompts and input shards from output aliases.
  Use the existing atomic output path. Keep both CPython hosts,
  dependencies and Wasm behavior unchanged.

## Costs and alternatives

A compact training checkpoint depends on the original model.
A full run remains more convenient for a user who wants a single
file. Requiring the base for export lets the command check the
same identity and layer layout as training before it writes.
A merged export temporarily needs a second model.

## Verification

Compare full and resumed runs across both CPython hosts, CPU and
available CUDA. Use an independent Python training calculation,
check frozen weights, moments, validation, strict merged export
and generation. Cover partial and complete restarts, an altered
base, aliases, corrupted inputs, optimizer state, mixed precision
and the existing dense modes. Run the guide against Transformers.

## Open questions

Can a local model directory serve as the same verified base
without requiring a Python bundling step?

## Decision and evidence

Implemented. The [adapter run](../workloads/rotary_train/src/adapters.goo)
seeds the CPU factors, validates the base once per run and retains
the header for periodic saves. [Checkpoint writes](../workloads/rotary_train/src/checkpoint.goo)
keep only the factors, progress and optimizer state. The
[reader](../workloads/rotary_train/src/validation.goo) checks
moments against trainable parameters in optimizer order.

The [command checks](../tests/rotary_adapter_training.py) compared
six updates to a separate PyTorch implementation on CPU and CUDA.
Both CPython hosts matched the uninterrupted run at every restart
point, including an epoch boundary. Cached and uncached generation
matched. BF16 computation reproduced a restart after four updates.
The five release rotary suites passed.

The [offline comparison](../tests/llama_fine_tuning.py) matched
all 21 exported weights after four CPU updates against a local
Transformers model with independently parameterized projections.
The maximum absolute difference was 7.46 × 10⁻⁹. On the four-block
[storage check](../workloads/rotary_train/README.md#resume-low-rank-adapter-training)
the first CPU checkpoint took 67,744 bytes versus 14,409,805 for
full fine-tuning. The original base is required for the adapter.
[RFC 0246](0246-local-llama-directories.md) adds another input
layout.
