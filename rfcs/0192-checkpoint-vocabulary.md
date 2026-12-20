# RFC 0192 · Checkpoint vocabulary for text generation

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Packed IDs](0174-packed-token-ids.md), [generation](0186-token-generation.md), [byte pairs](0188-byte-pair-encoding.md), [streaming](0190-streaming-byte-pairs.md)

## Problem

A 320-entry model can use many different tokenizers. A size check
cannot tell whether token 256 means `th`, `en` or two arbitrary bytes.
An accidental substitution changes prompts and decoded predictions.
Keeping only a file name makes moving a trained model difficult.

## Guide

With PyTorch installed, start at the repository root and use fresh
paths. Fit only on the training split. The trainer reads the declared
vocabulary size from the merge rules.

```sh
mkdir -p target/saved
goo run workloads/prepare_tokens -t wasm -- fit workloads/byte_lm/train.txt 280 target/saved/model.bpe
goo run workloads/prepare_tokens -t wasm -- encode target/saved/model.bpe workloads/byte_lm/train.txt target/saved/train.bin
GOO_BPE_VOCAB=target/saved/model.bpe GOO_CORPUS_FORMAT=u16le GOO_CORPUS=target/saved/train.bin \
  GOO_CONTEXT=4 GOO_STEPS=8 GOO_SAVE_STATE=target/saved/run.pt goo run workloads/byte_lm -t python
goo run workloads/byte_lm -t python -- generate target/saved/run.pt "the sun"
```

To resume, supply the same vocabulary bytes, even after moving the
file. A different vocabulary of the same size fails. To generate,
the trusted checkpoint is sufficient. The command reads no corpus
or external vocabulary. It prints JSON containing text and token IDs.

```python
import byte_lm

model = byte_lm.load_checkpoint("target/saved/run.pt")
assert byte_lm.bpe_vocabulary(model).startswith(b"GBPE\x01")
prompt = b"the sun"
raw, ids = byte_lm.generate_bytes(model, prompt, max_new_tokens=4)
assert raw.startswith(prompt) and ids
print(raw.decode("utf-8", errors="replace"))
```

## Rules

- `GOO_BPE_VOCAB` is an optional file path for training. Empty or
  absent selects the existing behavior. Otherwise read and validate
  a GBPE version 1 vocabulary. Use its actual size as the default
  for `GOO_VOCAB_SIZE` and reject an explicit mismatch. Validate
  before constructing a model. Check that it is a distinct file
  from training, evaluation, any manifest and its shards, weights
  and training state paths. Include symlink and hard-link aliases.
- Use only packed `u16le` or `u32le` data with this option, including
  every shard in training and validation. Preserve current ID bounds
  and window rules. The caller is responsible for using the declared
  tokenizer to produce the files. Bare IDs do not identify the rules.
- When enabled, store the exact vocabulary as `settings["bpe_vocab"]`
  in a full checkpoint. Vocabulary bytes may contain private text.
  Do not store the source path. On resume require the same setting
  and bytes. Reject a missing, malformed or changed vocabulary before
  assigning saved weights or optimizer state. An existing unannotated
  checkpoint stays unannotated when resumed. Weights-only files keep
  their original layout.
- `load_checkpoint` verifies the optional field's type, format and
  size against the model. Keep the verified bytes on the loaded
  model. `bpe_vocabulary(model)` returns them, or `b""` when absent.
  The returned vocabulary survives moving the model to a new device.
  `load_weights` cannot infer a vocabulary from tensors.
- Add `generate_bytes(model, prompt, max_new_tokens=32, temperature=0.0, top_k=0, seed=42, stop_id=-1)`.
  Accept a nonempty byte string and return `Result<(bytes, [int]), str>`
  in Goo. Expose defaults to Python and convert Goo errors to
  `ValueError`. Use the saved vocabulary to encode the entire prompt.
  Without one, support the standard 256-entry byte model. Reject
  other models with an explanation of how to use `generate`. Keep
  `generate` available for batched tensors and external tokenizers.
- Generate one row on the model device. Use the same sampling,
  stopping and cleanup as `generate`. Return the complete bytes and
  the actual ID sequence including the prompt. Do not re-encode the
  prediction. Stop IDs and generation counts refer to tokens. Apply
  the package's 2 MiB input and expansion bounds to a BPE prompt and
  result. Reject a BPE request whose prompt token count plus generation
  budget exceeds 2,097,152. Report a failed expansion without silently
  dropping bytes. Device and host limits still apply.
- Extend `generate STATE PROMPT` to these saved tokenizers. Preserve
  the original JSON format. Accept top-k and stopping values for
  the actual vocabulary, including IDs above 255. Decode UTF-8 with
  replacement only for display. Support both model variants on
  bytecode and native hosts. Keep inference independent of training
  settings and paths in the environment.

## Alternatives and costs

A sidecar avoids including learned fragments but can be lost or
substituted. A digest can check identity but cannot reconstruct the
rules. Including at most 261,125 bytes makes inference self-contained.
Embedding is opt-in. A caller with another tokenizer can continue
passing integer IDs directly.

## Compatibility

No changes to GBPE, packed files, raw models or weights-only exports.
The trainer wheel includes the Goo dependency. Clients need no
separately installed tokenizer for these predictions. Wasm still
handles portable preparation. Training and inference require a Python
host and PyTorch. Old clients cannot resume the extra setting.

## Verification

Use a fitted vocabulary, a separate held-out split and a saved
model. Check generation after removing the originals on both hosts
and from installed wheels. Compare prompt IDs and decoded bytes with
independent calls, including non-ASCII data, seeded generation and
a stop ID above 255. Check aliases, malformed vocabulary data,
equal-sized substitutions, exact restarts, raw models, old states
and unannotated large-vocabulary rejections.

## Open questions

A future self-describing packed format could carry vocabulary
identity with every shard. Other tokenizers may need different
metadata and decoding rules.

## Decision and evidence

Implemented the optional [training metadata](../workloads/byte_lm/src/vocabulary.goo)
and [byte generation](../workloads/byte_lm/src/completion.goo).
The [cross-host tests](../tests/saved_vocabulary.py) checked exact
resumption with a relocated vocabulary, rejected incompatible rules
of the same size and protected input files against output aliases.
After deleting the datasets and rules, CPython bytecode and native
clients reproduced decoded bytes and IDs, including UTF-8, arbitrary
bytes, seeded sampling and stopping on a merged token.

The [installed-wheel client](../tests/wheel_install.py) exercised a
standalone trainer without importing a separate tokenizer package.
The [guide](../workloads/byte_lm/README.md#save-the-tokenizer-with-the-checkpoint)
used 267 entries from a cap of 280. Existing external tokenizers
keep the ID-based API. Only trusted states are supported. Packed
integers alone cannot establish how a source file was tokenized.
