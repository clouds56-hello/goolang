# RFC 0174 · Packed token IDs and configurable vocabularies

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Packed windows](0168-byte-windows.md), [restart](0171-training-state.md), [evaluation](0172-held-out-evaluation.md), [shards](0173-ordered-shards.md)

## Problem

Python projects often already have a tokenizer, a vocabulary and
preprocessed IDs. A token such as 50000 should occupy one model
position. Interpreting its two serialized bytes independently changes
the vocabulary, targets and score. A useful migration path should
preserve the tokenizer's IDs and avoid per-ID Python objects in the
training loop.

## Guide

Use `GOO_VOCAB_SIZE` for the number of possible IDs. The valid range
for a vocabulary of size 512 is 0 through 511. Here is one tiny
corpus produced with Python's standard library.

```python
from pathlib import Path
import struct

ids = [1, 257, 7, 511, 42, 256, 3, 300] * 8
Path("tokens.bin").write_bytes(struct.pack("<64H", *ids))
```

The portable Goo sample `goo run workloads/token_ids -t wasm -- tokens.bin`
writes the same data. Choose one producer. Train from that file with
either Python host.

```sh
GOO_CORPUS=tokens.bin GOO_CORPUS_FORMAT=u16le GOO_VOCAB_SIZE=512 GOO_SAMPLER=stream GOO_STEPS=3 goo run workloads/byte_lm -t python
```

A pass has 48 overlapping windows of 17 IDs, exactly three batches.
Setting `GOO_VOCAB_SIZE=511` rejects ID 511. Use a size that covers
the largest ID, including reserved and special tokens. Keep the
tokenizer and its vocabulary mapping alongside the dataset.

## Rules

- A packed file contains consecutive unsigned integers in little-endian
  order with no header, padding, newline conversion or implicit delimiter.
  `u16le` uses two bytes per ID and `u32le` uses four. Use the same
  spellings in `GOO_CORPUS_FORMAT`, `GOO_EVAL_FORMAT` and the `format`
  of a [shard](0173-ordered-shards.md). Packed shards have no JSON field.
  The manifest may mix storage widths. Each file still begins a new
  context.
- Provide `pack_u16(ids: [int])` and `pack_u32(ids: [int])` in
  `datasets::tokens`. Return `Result<bytes, str>` and reject negative,
  out-of-width or oversized inputs. These helpers are for bounded
  preprocessing blocks on all targets. They preserve the values in
  source order.
- `GOO_VOCAB_SIZE` defaults to 256. Accept 2 through 262144 for this
  workload. Configure both the [embedding](https://docs.pytorch.org/docs/2.15/generated/torch.nn.Embedding.html)
  and output projection. Keep `create_model(device)` and
  `create_kernel_model(device, kernels)` at 256. Also expose
  `create_token_model(device, vocab_size)` and
  `create_token_kernel_model(device, kernels, vocab_size)` to Python.
- Expose `packed_sequences(data: bytes, format: str, vocab_size: i32,
  device: str) -> PyObject` to Python. Return the same overlapping
  `torch.int64` row layout as `byte_sequences`. Accept the two packed
  formats. Preserve IDs wider than 65535 and reject them if outside the
  configured vocabulary. Give the rows independent storage.
- The model still takes 16 inputs and 16 labels shifted by one token.
  Require at least 17 IDs per file. Reject partial integers and invalid
  ID ranges before using a block in an embedding or loss. Validate
  unsigned values before any narrowing. Apply range checks to ordinary
  byte input too when the selected vocabulary is smaller than 256.
  Check file length up front and ID values on demand when streaming.
  Preserve little-endian interpretation independently of host order.
- Random sampling loads a single packed corpus. With `stream` and
  `shuffle`, `GOO_CHUNK_CHARS` counts whole IDs for packed files.
  A reader takes at most that many per call. Count group sizes, batch
  size, context, validation predictions and throughput in tokens.
  Preserve at most the current group, one read and overlap during
  streaming. Never form a list of Python integers for file ingestion.
- Preserve settings, physical read positions, context overlap, pending
  groups and shuffle progress across restarts. Reject a vocabulary or
  storage format change, including a change within a manifest.
  Keep existing 256-token checkpoint settings compatible.
- Evaluation infers vocabulary size from the model. Reuse the held-out
  scoring rules in token units. For `N` IDs, score `N - 1` targets in
  one file. Compare perplexities only for the same tokenizer and data.

## Alternatives and costs

Textual lists in JSON are easy to inspect but require parsing and
expansion for every token. A new container with metadata could
self-describe the encoding. Headerless fixed-width files can be
written in blocks by existing tools and permit exact byte offsets.
The user must specify their format. Using PyTorch's
[unsigned input types](https://docs.pytorch.org/docs/2.15/tensor_attributes.html)
only for ingestion keeps subsequent indexing in the existing long
format. Larger vocabularies increase the embedding, projection,
logits and optimizer footprint. This workload sets the size limit.

## Compatibility

Existing text, JSON Lines and 256-token model calls retain their
behavior. Add packed cases to the local `datasets::shards::Encoding`
enum. Exhaustive matches in dependent Goo code need corresponding
arms. Keep the compiler and portable target ABIs unchanged.
The Python and native trainers share data and checkpoint files.

## Verification

Compare the guide producers byte for byte, including portable builds.
Check unsigned boundaries, endianness, short files, out-of-range IDs,
truncation, small read sizes and retained storage. Compare actual
rows, labels, loss, gradients, model dimensions, updating parameters,
perplexity and restarts with an independent reference. Test both
model variants, both Python hosts, manifests with mixed widths,
single-file and sharded state compatibility and default byte runs.

## Open questions

Tokenizer training, special token policies, variable context lengths,
distributed vocabularies and chunked output projection are separate
choices.

## Decision and evidence

Implemented in [datasets](../packages/datasets/README.md#write-packed-tokens)
and the [training workload](../workloads/byte_lm/README.md#train-on-packed-token-ids).
The headerless layout lets existing tokenizers write directly into
the input format. ID checks run before device transfer. The model
stores the configured vocabulary in the embedding and projection.

[The portable writer test](../tests/cli/shards.rs) compares the sample
with the Python code above on CPython, Bun, Node and native Linux.
[Training tests](../tests/token_ids.py) checked both model variants
in FP32 and BF16 on CPU, a real optimizer update through ID 65,539,
161 predictions over unequal shards, all samplers, nine restarts,
range failures and short or truncated input. Packed views preserved
IDs through 262,143 with independent storage. The previous trainer
and this version exchanged sharded 256-token checkpoints in both
directions with equal tensors, random state and cursor at step seven.
The host used for these checks is little-endian.
