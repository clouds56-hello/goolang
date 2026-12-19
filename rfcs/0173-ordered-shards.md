# RFC 0173 · Ordered dataset shards

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Lexical paths](0140-standard-library.md), [JSON Lines](0162-jsonl-training.md), [shuffling](0164-shuffled-training.md), [restart](0171-training-state.md), [evaluation](0172-held-out-evaluation.md)

## Problem

Many datasets arrive as separate files. Concatenating them can take
another full copy of the dataset. It can also create an unintended
prediction from the last byte of one file to the first byte of the
next. Users need a stable order, explicit boundaries and the ability
to resume without reading completed shards again.

## Guide

Put this JSON array in `workloads/byte_lm/train_shards.json`.

```json
[
  { "path": "train.txt" },
  { "path": "train.jsonl", "format": "jsonl", "field": "text" }
]
```

Inspect the order without importing Python or PyTorch.

```sh
goo run workloads/shard_plan -t wasm -- workloads/byte_lm/train_shards.json
```

```text
1 text workloads/byte_lm/train.txt
2 jsonl(text) workloads/byte_lm/train.jsonl
```

Train for six updates with a two-batch shuffle group. The stream
visits the text file first. An incomplete batch finishes its file.

```sh
GOO_CORPUS=workloads/byte_lm/train_shards.json GOO_CORPUS_FORMAT=shards GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=2 GOO_STEPS=6 goo run workloads/byte_lm -t python
```

The same command works with `-t native` on Linux. For validation
use a separate manifest with `GOO_EVAL_FORMAT=shards`. Passing a
manifest as ordinary `text` would train on its JSON spelling.
Select `shards` explicitly. The default `random` sampler rejects this
format. Choose `stream` or `shuffle`.

## Rules

- Introduce a portable Goo package `datasets`. Its `shards` module
  parses an ordered, nonempty JSON array of file entries. The manifest
  follows the existing `std::json::load` size and depth limits. Only
  the manifest must fit in memory. Return a typed result and include
  the one-based entry number in diagnostics.
- Each entry is an object with a required nonempty string `path`. An
  optional `format` is `text` by default or `jsonl`. Only JSON Lines
  accepts a `field`. It defaults to `text` and must be a nonempty
  string. Reject unknown keys, nested manifests, unrecognized formats,
  nulls in place of strings and NUL in paths. Resolve relative names
  against the manifest's directory with `std::path`. Preserve absolute
  names and lexical `..` components.
- Follow the written order on every pass. A repeated entry repeats
  that input. Use trusted manifests and keep them and their inputs
  immutable. The trainer checks file identities so validation cannot
  reuse a training file and outputs cannot overwrite any source,
  including through links. A manifest cannot include itself.
- Respect the single-file encoding and newline rules within each file.
  Each shard requires at least 17 normalized bytes. Each JSON record
  contributes its selected text followed by a newline as before.
  End the current window stream, batch and shuffle group at the shard
  boundary. Retain the shuffle generator across shards and passes.
  Training starts the next pass only when another update is requested.
- The sharded sampler uses bounded sequential reads with `stream` or
  `shuffle`. Limit open data readers to the active shard. Close them
  on transitions, final completion and exceptions. Keep memory bounded
  by the manifest and file metadata, a single reader's buffers and
  one group. Never assemble the concatenated corpus.
- Extend restart data for sharded runs with the active shard index,
  existing single-file cursor and the ordered input identities. Check
  manifest and file paths, sizes, modification times and decoding
  settings before resuming. Resume at the active file, including any
  remaining rows in a partial group. The chunk size may change.
- One validation pass scores each shard with fresh prediction context.
  For shard sizes `N_i` the total number of predictions is the sum of
  `N_i - 1`. Divide the combined loss by that count. Preserve training
  settings, mode, generators and optimizer. Allow `shards` in the
  Python `evaluate` function too.

## Alternatives and costs

A glob can pick up an unintended new file between runs. Concatenating
raw inputs loses the file boundary and can merge JSON records without
a final newline. A manifest fixes both order and decoding with an
upfront metadata cost proportional to the number of entries. Random
sampling across shards needs a separate index or a different loading
strategy. Shuffling within a bounded group preserves streaming.

## Compatibility

Keep single-file, embedded and weights-only behavior and existing
restart files. The new portable package supports Wasm, CPython and
native Linux. The training and evaluation consumers use PyTorch on
the two Python hosts.

## Verification

Run the guide and reject malformed manifests. Compare every input and
label against an independent per-file model with unequal sizes, mixed
formats, partial batches and repeated passes. Check independent
validation counts and loss, resume inside and at the end of a shard,
host changes, link aliases, modified inputs, deterministic artifacts,
bounded reads and cleanup on error. Measure peak memory as source
sizes grow.

## Open questions

Binary token shards, random-access indexes, per-document resets within
a shard and distributed work assignment can be specified separately.

## Decision and evidence

Implemented in [datasets](../packages/datasets/README.md) and the
[training workload](../workloads/byte_lm/README.md#train-on-shards).
The ordered array keeps the manifest portable and makes the order
explicit. An active file index plus the existing reader state was
enough to resume without reopening completed shards.

[Portable CLI checks](../tests/cli/shards.rs) cover the guide on
CPython, Wasm and native Linux. [Training checks](../tests/shards.py)
matched all inputs, labels, model and optimizer tensors over 24 CPU
updates, including twelve restarts between hosts. The independent
validation calculation covered 181 predictions. The tests exercise
reader cleanup, input changes and aliases. Single-file checkpoints
also crossed the old and new builds in both directions.

The [streaming benchmark](../scripts/benchmark_streaming.ts) compared
256 updates before and after extending the second shard by 128 MiB.
The sequential and shuffled runs retained the same outputs and stayed
within 4 MiB of their original peak resident sizes on both hosts.
