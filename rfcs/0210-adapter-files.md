# RFC 0210 · Compact adapter files

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Standalone models](0201-standalone-models.md), [epoch selection](0206-fine-tuning-epoch-selection.md), [low-rank tuning](0208-low-rank-fine-tuning.md)

## Problem

When several projects already have the same model, sending a full
model for every fine-tuned variant duplicates most weights. The
recipient needs the learned factors, the exact base they belong to
and a way to obtain ordinary model weights. A shape check alone
can accept a completely different model.

## Guide

Keep a trusted base file and share the small adapter with anyone
who has the same base. Run the following on a CPU with PyTorch.

```sh
mkdir -p target/adapter
printf '%s\n' '{"prompt":"x=","completion":"x"}' '{"prompt":"y=","completion":"y"}' >target/adapter/train.jsonl
GOO_STEPS=4 GOO_LAYERS=2 GOO_SAVE_STATE=target/adapter/base.pt goo run workloads/byte_lm -t python
GOO_LORA_RANK=4 GOO_LORA_OUTPUT=adapter GOO_EPOCHS=3 \
  goo run workloads/byte_lm -t native -- \
  fine_tune target/adapter/base.pt target/adapter/train.jsonl target/adapter/small.pt
goo run workloads/byte_lm -t python -- \
  merge_adapter target/adapter/base.pt target/adapter/small.pt target/adapter/model.pt
goo run workloads/byte_lm -t native -- generate target/adapter/model.pt x=
```

A Python caller with the installed module can use the model directly.

```python
from byte_lm import load_adapted_model

model = load_adapted_model("target/adapter/base.pt", "target/adapter/small.pt")
assert not model.training
```

If the recipient has a standalone export of a training checkpoint,
use that export as the base for fine-tuning as well. The two files
can contain identical weights while differing in their bytes.

## Rules

- `fine_tune` accepts `GOO_LORA_OUTPUT=merged|adapter`. The default is
  the current standalone output. Adapter output requires a positive
  `GOO_LORA_RANK`. Other commands ignore this setting. Keep the same
  training, validation on merged weights, optional best-epoch ranking,
  final weight checks and publication rules. The winning factors must
  give the model whose score won. Preserve an existing output on
  failure, including a failure after staging an improvement.
- Use a PyTorch weights-only dictionary with exactly six fields.
  `format` is `"goo.byte_lm.adapter"`. `version` is integer 1.
  `base_sha256` is the lowercase hexadecimal SHA-256 digest of the
  complete base file. `rank` is the positive integer rank. `scale` is
  the positive finite floating-point multiplier `alpha / rank`.
  `factors` is a dictionary of FP32 CPU tensors. No optimizer,
  tokenizer, base weights or input paths are stored.
- For each layer numbered from zero, store `i.linear1.down`,
  `i.linear1.up`, `i.linear2.down` and `i.linear2.up`. Use the same
  numbering for one layer. Require the exact keys and shapes from
  [RFC 0208](0208-low-rank-fine-tuning.md), contiguous unshared storage
  of the exact size, finite values and no gradient tracking. Reject
  unexpected fields, wrong types (including Boolean integers), bad
  scales, invalid ranks and incompatible bases.
- Use trusted files that remain unchanged during a run. Identify the
  base by its bytes so copies and renames work. Stream its digest
  using Python's standard library. Check for changes to the base
  during adapter training and loading using file identity, size and
  timestamps. A changed or mismatched base must prevent publication.
  This check detects mistakes. It does not establish trust in a file
  or coordinate concurrent writers.
- `load_adapted_model(base, adapter, device="cpu")` loads a new model
  on the requested device. Apply the factors in FP32 with gradient
  tracking and autocast disabled. Check merged weights for finiteness.
  Return a model in evaluation mode with ordinary trainable parameters
  and the original tokenizer, variant and sharing. Preserve random
  streams. On the same device with the same numerical settings its
  weights must agree with direct merged output. Report adapter
  validation failures to Python as `ValueError`. Ordinary Python I/O,
  deserialization and base model errors retain their existing behavior.
- `merge_adapter BASE ADAPTER OUTPUT` publishes a standalone model
  using `GOO_DEVICE` (default CPU). Reject path aliases, use atomic
  replacement and keep the input files unchanged. The existing loader
  opens the output without either source. An adapter alone is neither
  a standalone model nor a restart checkpoint.

## Alternatives and costs

Binding to an exact file needs one additional sequential read of the
base, even for a large training checkpoint. Computing an identity from
logical tensors would need a canonical representation of every setting,
weight and tokenizer. Exact file matching is easy to reproduce. A
standalone base avoids hashing unrelated optimizer state. Small model
files may see little benefit from factoring after serialization costs.
Ordinary merged output avoids this additional read and dependency on
another file.

## Compatibility

Keep existing model formats and defaults. Both Python hosts can write
and merge adapters. Installed Python clients can also consume them.
This change adds no dependency to portable targets.

## Verification

Compare direct and reconstructed models across hosts, including
different ranks, tied embeddings, saved byte-pair rules, kernels,
validation selection and malformed inputs. Check isolated installs,
file sizes, weight and prediction equality, modes and RNG, aliases
and late failures.

## Open questions

A future version could support additional projections or a portable
identity based on logical model contents.

## Decision and evidence

Implemented [adapter files and merging](../workloads/byte_lm/src/adapter_files.goo).
An exact file identity makes a wrong base detectable before applying
a single update. The cost is an extra read of the base even when a
training checkpoint includes large optimizer tensors. The ordinary
merged output remains the default.

The [CPU comparison](../tests/adapter_files.py) checked both hosts,
a fresh Python installation, epoch selection, tied weights, tokenizers,
hooks, modes, RNG, malformed adapters and failures during publication.
Reconstructed weights, logits and generated bytes agreed. Two layers
at rank 4 used 9,251 adapter bytes versus 144,861 standalone bytes.
Four tied kernel layers at rank 3 used 41,521 versus 2,274,457 bytes.
Adapter sizes exclude the base.
