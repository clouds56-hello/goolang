# RFC 0228 · Train a rotary decoder on packed token IDs

**Status** Implemented
**Opened** 2026-12-20
**Related work** [packed IDs](0174-packed-token-ids.md), [rotary sampling](0225-rotary-sampling.md), [streaming](0226-rotary-streaming.md), [update restarts](0227-rotary-update-restarts.md)

## Problem

Many Python training projects already have a tokenizer and a
tokenized corpus. Retokenizing examples as raw bytes changes
their length and prediction targets. The rotary decoder can
model a larger vocabulary, but the command currently assumes
one byte per token. Allow a project to keep its original ID
assignments throughout training, restart and generation.

## Guide

From a fresh `target/packed` directory, use the portable
[byte-pair tokenizer](../packages/bpe/README.md) to prepare a
small example corpus. This Linux build uses a native preparation
command. Fit on training data only.

```sh
cargo build --release --locked
mkdir -p target/packed
git show f97736c:docs/targets.md > target/packed/train.md
git show f97736c:docs/macros.md > target/packed/held_out.md
printf 'The compiler ' > target/packed/prompt
target/release/goo build workloads/prepare_tokens -t native -o target/packed/prepare
target/packed/prepare fit target/packed/train.md 320 target/packed/merges.bpe
target/packed/prepare encode target/packed/merges.bpe target/packed/train.md target/packed/train.ids
target/packed/prepare encode target/packed/merges.bpe target/packed/held_out.md target/packed/valid.ids
target/packed/prepare encode target/packed/merges.bpe target/packed/prompt target/packed/prompt.ids
```

This example reports 320 entries and an eight-token prompt.
Use the actual vocabulary size for your data. Run with a matching
CPython and PyTorch on both hosts.

```sh
export CUDA_VISIBLE_DEVICES=""
export GOO_CORPUS_FORMAT=u16le GOO_EVAL_FORMAT=u16le GOO_VOCAB_SIZE=320
export GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=4 GOO_EPOCHS=4
export GOO_SAVE_STATE=target/packed/model.pt
GOO_MAX_UPDATES=5 target/release/goo run workloads/rotary_train -t python -- target/packed/train.ids target/packed/valid.ids
GOO_RESUME="$GOO_SAVE_STATE" target/release/goo run workloads/rotary_train -t native -- target/packed/train.ids target/packed/valid.ids
GOO_SEED=73 GOO_TEMPERATURE=0.8 GOO_TOP_K=12 target/release/goo run workloads/rotary_train -t python -- generate_ids u16le target/packed/model.pt target/packed/prompt.ids target/packed/reply.ids
```

In Python with the [tokenizer wheel](../packages/bpe/README.md#fit-train-and-generate)
installed, decode the result including the prompt.

```python
from pathlib import Path
from struct import iter_unpack
import goo_bpe

root = Path("target/packed")
vocabulary = (root / "merges.bpe").read_bytes()
reply = (root / "reply.ids").read_bytes()
ids = [token for token, in iter_unpack("<H", reply)]
assert len(ids) == 8 + 32
response = goo_bpe.decode(ids, vocabulary)
assert response.startswith(b"The compiler ")
print(response.decode("utf-8", errors="replace"))
```

A Python project can instead supply its own tokenizer. Use
`struct.pack("<H", token)` or `struct.pack("<I", token)` for
each unsigned ID. A 320-entry model rejects an input containing
ID 320. A partial trailing ID fails even if all earlier IDs
are valid.

## Rules

### Training

- Add `u16le` and `u32le` to both `GOO_CORPUS_FORMAT` and
  `GOO_EVAL_FORMAT`. Read a headerless, tightly packed sequence
  of unsigned little-endian IDs. Use `stream` or `shuffle`.
  Accept either format on an ordered manifest entry. A packed
  corpus can mix widths across files and splits. Require all
  entries in both splits to be packed, or all to be raw bytes.
  Preserve the existing meaning of `text`.
- `GOO_VOCAB_SIZE` selects the number of token IDs, from 2 to
  262,144, default 256. Keep raw byte training at 256. A packed
  file can use any subset of the vocabulary. The caller is
  responsible for using the same tokenizer and token assignments
  for every file, evaluation and prompt.
- Each file must have at least two tokens and no trailing bytes.
  Check every ID against the vocabulary on CPU during the
  existing bounded digest scan, before evaluation or training.
  Keep using at most 1 MiB per file read in that scan. Include
  the width in each packed file's ordered identity. Check the
  header settings, vocabulary and input fingerprints on resume.
  The model configuration supplies the vocabulary size. Mark
  packed checkpoints in `settings` with `token_format="packed"`.
- Use token units for the context, window advance, row offsets,
  targets, batch and group limits, loss and accuracy. Never
  predict across file boundaries. Retain per-file metadata,
  one shuffle group and the current batch. Store a packed
  group as int32 on CPU and convert the selected batch to
  int64 for the model. Preserve the compact uint8 path for
  byte training. A single region read is bounded by the file
  width times `(group_rows × context + 1)` bytes.
- Keep both checkpoint versions and their update and validation
  semantics. Preserve raw byte settings, digests, results and
  recovery. Changing a packed file's width changes the data
  identity even if the decoded token list would match.

### Generation

- Add `generate_ids FORMAT MODEL PROMPT OUTPUT`. `FORMAT` is
  `u16le` or `u32le` for both prompt and output. Choose the
  width independently of training files. Require the output
  width to represent the whole model vocabulary, including
  unseen IDs. Reject `u16le` above 65,536 entries.
- Accept either a packed or a byte checkpoint for this command.
  Keep `generate` for byte checkpoints only. Reject its use on
  a packed model even when that model has 256 entries. Require
  the actual model configuration to agree with the weights.
- Read one through `max_length` complete IDs. Bound the read
  to the maximum prompt in bytes plus one. Check every prompt
  ID against the restored vocabulary on CPU. Validate `GOO_TOP_K`
  and `GOO_STOP_ID` using that vocabulary. Preserve the existing
  sampling, RNG, device, alias checking and atomic output rules.
  Include the exact prompt prefix and all generated IDs in order,
  including any sampled stop ID. Zero predictions copy the prompt.
- Return the IDs without interpreting token strings or injecting
  special tokens. The source tokenizer is external to this format.

## Alternatives and costs

A tensor archive requires Python tooling to inspect. A plain ID
file is usable by Wasm, Python and native data producers. Its width
and vocabulary must be supplied explicitly when they differ from
the defaults. Scanning for invalid IDs costs CPU work at startup
but catches an invalid index before it can reach a device kernel.
Larger vocabularies increase memory for weights, AdamW and logits.
A separate model bundle could store the tokenizer for deployment.

## Compatibility

Both training hosts require CPython and PyTorch. A Python loop can
load the weights into `rotary_lm.make_decoder(**config)` as before.
Keep the original byte trainer, [dataset packers](../packages/datasets/src/tokens.goo)
and shard manifest format compatible. No change to the default
raw-byte command or its generated output.

## Verification

Compare every row, label mask, gradient, update, checkpoint and
restart with an independent reader and Python training loop.
Use short windows, unequal file sizes, mixed widths, IDs above
65,535, corrupt or truncated files, changed input formats, values
near unsigned limits, invalid prompt and generation options,
and preserved outputs. Exercise CPU, available CUDA and both
hosts. Run a fitted tokenizer end to end. Check the original
byte modes and the existing packed reader.

## Open questions

How should a future export identify or include an external
tokenizer without requiring it at training time?

## Decision and evidence

Implemented. Both trainers use the same
[unsigned CPU storage](../packages/tensors/src/packed.goo).
The [rotary reader](../workloads/rotary_train/src/files.goo)
checks the full vocabulary range and includes encoding width
in the identity of packed files. The [ID command](../workloads/rotary_train/src/completion.goo)
keeps the tokenizer external and the result unambiguous for a
caller using either width.

With 320 entries the guide produced 18,957 training IDs and
3,454 validation IDs. The bytecode-to-native restart at update 5
matched every uninterrupted checkpoint field at update 52.
Both commands, fresh installs of both wheel pairs and an
independent reference agreed on all 40 output IDs. They decoded
to 63 bytes beginning with `The compiler to`. This small example
checks interoperability. The [three-seed comparison](../workloads/rotary_train/README.md#compare-vocabulary-sizes)
uses bits per source byte to keep the scoring unit fixed.

The [ID tests](../tests/rotary_tokens.py) compare unequal files and
mixed-width groups with independent Python windows. FP32 and BF16
matched on CPU and CUDA, including restarts. Both devices exercised
a 262,144-entry model and an explicit prediction of ID 262,143.
An ID of 4,294,967,295 beyond the first digest chunk failed before
the first forward. Invalid widths, lengths, modes, prompt IDs and
changed manifests preserved prior output. Both hosts passed all
seven tensor tests. The release rotary suite and the original
byte trainer's shard, ID, restart, saved vocabulary and generation
checks also passed.
