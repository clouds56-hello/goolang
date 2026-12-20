# RFC 0247 · Export a local Llama decoder directory

**Status** Implemented
**Opened** 2026-12-20
**Related work** [directory import](0246-local-llama-directories.md), [adapter checkpoints](0245-rotary-adapter-training.md), [Transformers model files](https://huggingface.co/docs/transformers/v5.6.2/en/models), [safetensors writer](https://huggingface.co/docs/safetensors/api/torch)

## Problem

After an experiment, a project should be able to reload the
result as a local model. A plain state dictionary still needs a
compatible model instance and a separate configuration. Large
weights should also be exportable without constructing another
full dictionary of converted tensors.

## Guide

Install the rotary wheel, PyTorch and safetensors. This example
uses Transformers to check the result offline.

```python
from pathlib import Path
from tempfile import TemporaryDirectory

import torch
from transformers import LlamaForCausalLM
import rotary_lm

torch.manual_seed(247)
model = rotary_lm.make_decoder(83, width=32, heads=4, kv_heads=2, tie_embeddings=True)
ids = torch.tensor([[2, 3, 5, 7, 11]])
with TemporaryDirectory() as temp:
  target = Path(temp) / "decoder"
  rotary_lm.save_llama_dir(model, target, max_shard_bytes=16384)
  python_model = LlamaForCausalLM.from_pretrained(target, local_files_only=True)
  torch.testing.assert_close(model(ids), python_model(input_ids=ids).logits,
    atol=1e-5, rtol=1e-4)
  restored = rotary_lm.from_llama_dir(target)
  assert restored.tokens.weight is restored.head.weight
```

Writing to an existing directory raises `ValueError`, even if it
is empty. For an adapted model, pass `merge_lora(model)`. Keep the
tokenizer and generation settings with the original project.

## Rules

- `save_llama_dir(model, path, max_shard_bytes=5000000000)`
  takes a dense rotary decoder and a fresh directory name. Require
  an existing parent directory and positive byte limit. Return
  `None` after publishing. Reject unsupported dtypes, nonfinite
  weights, incorrect shapes, unexpected sharing and unmerged
  adapters. Leave input weights, gradients, modes and RNG intact.
- Write a normalized `config.json` for the stored decoder,
  including head geometry, context length, normalization epsilon,
  rotary base, padding and embedding sharing. Set start and stop
  IDs to null. Tokenizer assets, chat templates, per-run execution
  options, optimizer state and generation policy are out of scope.
- Convert query and key coordinates as for `llama_state_dict`.
  Keep the weight dtype. Store a tied vocabulary just once under
  `model.embed_tokens.weight`. Plan groups in decoder weight order.
  Limit the sum of tensor payload bytes in each group. Place an
  oversized tensor alone and never split it.
- Use `model.safetensors` for one group. For multiple groups use
  numbered shards and `model.safetensors.index.json` with
  `weight_map`, `total_size` and `total_parameters`. Convert one
  group at a time into contiguous CPU storage. Include PyTorch
  metadata and keep the optional safetensors dependency local to
  directory operations.
- Write in a private temporary directory beside the destination.
  Publish the finished directory only after all files succeed.
  Reject occupied names, including symlinks. Preserve existing
  files on failures.
- `rotary_train export_llama_dir CHECKPOINT OUTPUT` accepts
  completed and partial checkpoints. Use the saved training
  context. Reconstruct and merge adapters using `GOO_INIT_LLAMA`.
  Use `GOO_EXPORT_SHARD_BYTES` to override the default limit.
  Keep existing state-dictionary exports and both CPython hosts.
  Wasm preprocessing is unchanged.

## Costs and alternatives

A fresh directory avoids stale shards from previous exports.
Keeping a second configuration supplied by the user could preserve
more metadata, but it could also describe weights or attention
behavior that the saved decoder does not implement. Keep this
interface specific to the supported architecture. Merging still
requires space for a separate dense decoder.

## Verification

Compare reloads by Goo and Transformers without network access.
Check single and multiple files, oversized tensors, group sizes,
tied and untied storage, dtype, all weights, logits, generated IDs
and failure cleanup. Exercise command exports of dense and adapter
runs, both wheel formats, CPU and available CUDA.

## Open questions

Which tokenizer interface should a Goo client use for raw text?

## Decision and evidence

Implemented in [the directory writer](../workloads/rotary_lm/src/llama_export.goo)
and [the training command](../workloads/rotary_train/src/initial.goo).
Publishing from a temporary directory keeps failed writes separate
from the final path. A separate callback for each tensor group lets
the native host release those temporary tensors before the next
group. Clearing a dictionary alone left a tensor alive until GC.

[Reader and writer checks](../tests/llama_directory_export.py) covered
one and multiple files, oversized matrices, temporary tensor lifetimes,
failures during writing and rename, and protection of existing paths.
[Command checks](../tests/rotary_directory_training.py) used partial
and complete dense and adapter runs. Offline Transformers 5.27.1 and
Goo reloaded FP32, FP16 and BF16 tensors exactly on CPU and CUDA.
Six greedy FP32 tokens agreed. The largest absolute FP32 logit
differences in the fixtures were 6.26e-7 on CPU and 4.77e-7 on CUDA.
Both Python hosts, installed wheels and all five rotary release
suites passed. These are small local models without a tokenizer.
