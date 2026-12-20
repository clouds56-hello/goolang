# RFC 0246 · Load a local Llama safetensors directory

**Status** Implemented
**Opened** 2026-12-20
**Related work** [weight mapping](0239-llama-weight-transfer.md), [adapter runs](0245-rotary-adapter-training.md), [Transformers checkpoint layout](https://huggingface.co/docs/transformers/v5.6.2/en/models), [safetensors reader](https://huggingface.co/docs/safetensors/en/index)

## Problem

A project may already keep a local `save_pretrained` directory.
Preparing a second archive requires another serialization pass
and a Python model instance or a separate conversion script. Load
the existing files directly and release each source shard before
opening the next one.

## Guide

Install `safetensors` alongside PyTorch for this input format. This
example uses Transformers to create two local inputs. Goo only
needs the files.

```python
from pathlib import Path
from tempfile import TemporaryDirectory

import torch
from transformers import LlamaConfig, LlamaForCausalLM
import rotary_lm

torch.manual_seed(246)
source = LlamaForCausalLM(LlamaConfig(vocab_size=83, hidden_size=32,
  num_attention_heads=4, num_key_value_heads=2, num_hidden_layers=2,
  tie_word_embeddings=True, intermediate_size=75, max_position_embeddings=64))
ids = torch.tensor([[7, 17, 21, 56]])
with TemporaryDirectory() as root:
  for size in ["1MB", "6KB"]:
    folder = Path(root) / size
    source.save_pretrained(folder, max_shard_size=size)
    model = rotary_lm.from_llama_dir(folder)
    torch.testing.assert_close(model(ids), source(input_ids=ids).logits,
      atol=1e-5, rtol=1e-4)
    assert model.tokens.weight is model.head.weight
```

Use `GOO_INIT_LLAMA=path/to/folder` with the existing rotary training,
adapter restart, generation or export commands. A directory with
both `model.safetensors` and `model.safetensors.index.json` fails
because it specifies two layouts.

## Rules

- `from_llama_dir(path, compact_attention=False, checkpoint_blocks=False)`
  accepts a local directory via a string or text path-like object.
  Read `config.json` and the standard single file or shard index.
  No network access, model code, tokenizer or Transformers import.
  Import `safetensors` only for the directory reader.
- Parse JSON objects with unique keys. An index has a nonempty
  `weight_map` from tensor name to sibling `.safetensors` filename.
  Reject paths outside the model directory, linked shards pointing
  to the same file, missing files, keys on the wrong shard, and
  missing or extra tensors. Check `metadata.total_size` and
  `metadata.total_parameters` if present. Ignore unrelated files.
- Use [`safe_open`](https://huggingface.co/docs/safetensors/en/index)
  with the PyTorch framework on CPU. Validate keys, shape, floating
  dtype and finiteness. Transfer one tensor at a time into independent
  decoder storage. Never retain an entire second dictionary of
  source tensors. Keep one shard open at a time.
- Apply the configuration and coordinate rules of RFC 0239.
  Accept a tied embedding without a separate `lm_head.weight`.
  If both are stored for a tied model they must have equal values.
  Return a trainable CPU model in the source dtype, preserving
  RNG state and internal sharing. Never write to its source files.
- The training command accepts directories in all places it accepts
  an initial Llama bundle. Respect the original context limit and
  use FP32 training parameters. Keep the same adapter identity
  across equivalent bundles, single files and sharded directories.
  Protect input paths, including links, against conflicting
  checkpoints, data and output paths.
- Keep existing PyTorch-only bundle loading, both CPython module
  formats and Wasm behavior. A missing optional reader must have
  an actionable diagnostic.

## Costs and alternatives

Each source weight needs validation and conversion. Opening many
small shards adds overhead. Reading through Transformers would
introduce model construction and broader dependencies. Delegating
file decoding to safetensors keeps this change about supported
model semantics and transfer.

## Verification

Exercise real local single-file and sharded saves on both hosts
and installed wheels, tied and separate vocabularies, grouped
heads and reduced precision. Check resource lifetime, isolation,
malformed files and indices, output aliases, missing dependencies,
cross-format restarts, strict merged export and generation. Include
CPU and available CUDA runs without downloading a model.

## Open questions

How should a Goo command publish a new local model directory
without affecting the original one?

## Decision and evidence

Implemented. The [directory checks](../workloads/rotary_lm/src/llama_directory.goo)
resolve a local file set and protect file identities. The
[weight reader](../workloads/rotary_lm/src/safetensors.goo)
validates the declared layer count against available keys before
building the mapping. It copies one tensor at a time, then checks
source file identities again before installing the decoder.
The [training input](../workloads/rotary_train/src/base.goo)
supports this path and the original trusted PyTorch bundle.

The [local model checks](../tests/llama_directory.py) verify
file and tensor lifetimes, rejected layouts, tied and separate
vocabularies, FP32, FP16 and BF16. Both hosts passed on CPU and
CUDA and both installed wheel formats passed on CPU. The maximum
absolute FP32 logit difference was 1.2 × 10⁻⁷ or less.
The [command checks](../tests/rotary_directory_training.py)
matched six updates and generated IDs across single-file,
sharded and bundle inputs on each device. Both dense and adapter
runs passed, as did all five release rotary suites with the
PyTorch-only environment.

See [RFC 0247](0247-llama-directory-export.md) for the reverse
direction.
