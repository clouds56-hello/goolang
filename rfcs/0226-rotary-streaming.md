# RFC 0226 · Stream rotary training windows across files

**Status** Proposed
**Opened** 2026-12-20
**Related work** [dataset manifests](0173-ordered-shards.md), [epoch loop](0218-python-training-epoch.md), [training command](0222-rotary-training-command.md)

## Problem

The rotary trainer converts both corpora to int64 tensors and keeps
a view for each window. Its global PyTorch shuffle also needs space
proportional to the number of rows. For a large corpus we need to
bound resident data, control which windows may be shuffled together
and reproduce the next batch after an epoch checkpoint. The end of
one file must never train the model to predict the start of another.

## Guide

This example uses two independent training shards and a single
held-out file. From the repository root with Goo and PyTorch
installed, prepare a small reproducible split.

```sh
mkdir -p target/stream
git show f97736c:docs/targets.md > target/stream/targets.md
git show f97736c:docs/primitives.md > target/stream/primitives.md
git show f97736c:docs/macros.md > target/stream/held_out.md
printf '[{"path":"targets.md"},{"path":"primitives.md"}]\n' > target/stream/train.json
goo run workloads/shard_plan -t wasm -- target/stream/train.json
export GOO_CORPUS_FORMAT=shards GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=4
export GOO_SAVE_STATE=target/stream/model.pt
GOO_EPOCHS=1 goo run workloads/rotary_train -t python -- target/stream/train.json target/stream/held_out.md
GOO_EPOCHS=2 GOO_RESUME="$GOO_SAVE_STATE" goo run workloads/rotary_train -t native -- target/stream/train.json target/stream/held_out.md
```

Swapping the two entries before resuming is an error. Making the
validation file a hard link to either training shard also fails.
With a pair of ordinary files, omit `GOO_CORPUS_FORMAT` and use
`GOO_SAMPLER=stream` for sequential order.

## Rules

- Keep the current `random` sampler as the default. It takes two
  single files and maintains the existing in-memory order, checkpoint
  settings and Python sample results. Support two new values of
  `GOO_SAMPLER`. With `stream`, keep all windows in order. With
  `shuffle`, permute rows within each bounded training group.
  Validation always uses sequential order in these two modes.
- Accept `GOO_CORPUS_FORMAT` and `GOO_EVAL_FORMAT` independently.
  The default `text` means one raw byte file. `shards` uses the
  existing [datasets package](../packages/datasets/README.md)
  to read a trusted ordered manifest with relative or absolute
  paths. Require a streaming sampler for manifests. Accept only
  `text` entries for this 256-token model. Bytes need no decoding.
- Check that every input is a regular file. Each data file needs
  at least two bytes. Keep manifests distinct from data files.
  Reject references shared between the splits, including file
  aliases. A repeated training entry intentionally repeats its
  data. Keep output and resume paths separate from all inputs.
- Start a new sequence at each file. Split the file into windows
  of at most `GOO_CONTEXT + 1` bytes advancing `GOO_CONTEXT`
  each time. Keep a final partial row if it has a target. Each
  file contributes exactly `size − 1` targets. Concatenate the
  rows in manifest order. Batches and shuffle groups may contain
  rows from several files. Never join the files' bytes. Pad each
  batch to its own longest row and supply the same Boolean mask
  as the in-memory loader.
- Use a sequential zero-worker DataLoader over a lazy row range.
  Read contiguous regions with explicit bounds. For `stream`
  and validation, fetch up to one batch per group. For `shuffle`
  read up to `GOO_SHUFFLE_BATCHES × GOO_BATCH_SIZE` rows. The
  batch count defaults to 8 and ranges from 1 to 4,096. Keep the
  same group size for the whole run except for a short last group.
  Compact storage uses one byte per token before batch conversion.
  Never materialize all row offsets or a corpus-wide permutation.
- The first epoch is numbered one. Index groups starting at zero.
  Let `groups` be the number of groups in a training epoch. For
  each group, use the CPU `torch.randperm` of its actual row count
  with a fresh CPU generator seeded with
  `(seed + (epoch - 1) * groups + index) % 2⁶³`.
  This makes the order independent of the number of earlier reads
  and of model RNG consumption. The ordinary iterator startup draw
  still belongs to the PyTorch state saved at epoch boundaries.
- Compute file digests in bounded chunks at startup, including on
  restart. In streaming modes record the data formats, sampler,
  active group size and ordered content fingerprints in checkpoint
  settings. Include file boundaries and repetitions in the identity.
  Moving files and rewriting manifest paths while preserving the
  ordered file bytes is allowed. Require files to remain immutable
  during the run. Check file identity and metadata on subsequent
  reads. Detect short reads. A failure leaves the last published
  checkpoint available.
- A checkpoint is still an RFC 0222 epoch checkpoint. Initiate a
  new loader for the next epoch. Restore generator states after
  construction and before iterating, skip completed evaluations
  and allow either host to resume the other. Inference still only
  needs the checkpoint and a prompt.

## Alternatives and costs

A global permutation mixes distant rows but costs memory or
random reads. A bounded group can use large sequential reads and
a local permutation. Shuffling within a group preserves locality
and can also preserve unwanted topic order. Mix the source shards
appropriately. The startup digest pass reads the entire input once
per launch. It catches content edits even if the file length and
timestamp have been restored.

## Compatibility

PyTorch is needed for training on both hosts. Manifest inspection
remains portable to Wasm. Existing shuffled in-memory and original
byte-trainer checkpoints retain their formats. The two trainers
share the manifest syntax. The rotary sampler keeps its own window
and seed rules.

## Verification

Compare each row, mask, loss, gradient, AdamW update and restart
field to an independent Python pipeline. Use uneven files, one-byte
targets, repeated paths, dropped and reordered shards, partial
groups, single files, shuffled restarts on both hosts and deliberate
read errors. Inspect actual buffer and read sizes on a large input.
Train on multiple real documents and compare results across hosts.
Check old checkpoints, standalone inference and available CUDA.

## Open questions

An update-level restart would also need the next logical row and
the running metrics. How can it preserve iterator random state when
resuming midway through a group?

## Decision and evidence

Proposed to scale the existing training command to bounded reads
while keeping deterministic epoch boundaries.
