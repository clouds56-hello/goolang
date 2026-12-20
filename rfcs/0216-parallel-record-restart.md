# RFC 0216 · Restart data parallel training on JSON Lines shards

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Training state](0171-training-state.md), [fine-tuning](0202-supervised-fine-tuning.md), [data parallel training](0214-data-parallel-training.md)

## Problem

Separate workers may have different numbers of examples and labels.
Repeating the short shard changes the objective. Dropping the tail
loses a training example. After an interruption a worker needs its
own next record as well as the common model and optimizer.

## Guide

Run on Linux with CPU PyTorch, Gloo, Bun and matching CPython headers.
Use a fresh directory for the example. Each process reads one file.

```sh
cargo build --release --locked
mkdir -p target/parallel
cat >target/parallel/first.jsonl <<'JSONL'
{"prompt":"sky: ","completion":"blue\n"}
{"prompt":"grass: ","completion":"green\n"}
{"prompt":"snow: ","completion":"white\n"}
JSONL
cat >target/parallel/second.jsonl <<'JSONL'
{"prompt":"fire: ","completion":"red\n"}
JSONL
GOO_DEVICE=cpu GOO_STEPS=2 GOO_SAVE_STATE=target/parallel/base.pt \
  target/release/goo run workloads/byte_lm -t python
export GOO_EPOCHS=2 GOO_BATCH_SIZE=2 GOO_SAVE_STATE=target/parallel/state.pt
GOO_STEPS=1 bun scripts/train_parallel.ts fine_tune target/parallel/base.pt \
  target/parallel/first.jsonl target/parallel/second.jsonl target/parallel/prefix.pt
GOO_RESUME=target/parallel/state.pt bun scripts/train_parallel.ts --native \
  fine_tune target/parallel/base.pt target/parallel/first.jsonl \
  target/parallel/second.jsonl target/parallel/model.pt
```

After the first update, worker zero has one row left in the first
epoch. Worker one contributes no labels on the second update. After
the restart the workers complete four updates in total and have
seen every row exactly twice. Changing `GOO_BATCH_SIZE` on resume
is an error.

## Rules

- Add `fine_tune_parallel(base, shards, output)` to the Python-facing
  training module. Every worker calls it with the same ordered list
  of JSON Lines paths and the same environment. Use the initialized
  CPU Gloo group of RFC 0214. The local launcher supplies two workers.
  A library caller owns group setup and shutdown. The empty command
  line still runs the small in-memory example.
- Start from a trusted standalone model or full training checkpoint.
  Keep its tokenizer, architecture, attention setting and weights.
  Start a new AdamW optimizer. Train all parameters. Use fixed file
  order and zero dropout. Require a shared filesystem with one
  distinct regular shard per rank. Read only the rank's own records.
- Stream LF or CRLF records in binary mode. Accept the last line
  without a terminator. Decode strict UTF-8 JSON, retain the Goo
  line limit of 16 MiB and use the fine-tuning prompt and completion
  checks, byte or saved byte-pair tokenizer and 2 MiB local batch
  limit. Use `GOO_PROMPT_FIELD` and `GOO_COMPLETION_FIELD` to
  select fields. Preserve a partially filled batch.
- `GOO_BATCH_SIZE` limits rows **per worker**. Empty or exhausted
  shards participate with a single ignored label while peers have
  data. Count only actual rows and completion labels in reports.
  End the epoch once all files end. Reject an entirely empty epoch.
  Report malformed data before any worker trains that batch.
- Use the token-weighted objective, local microbatches, optional
  BF16 autocast, activation checkpointing, loss layout, gradient
  clipping and one optimizer step per global batch. Count the
  learning-rate schedule over all successful updates including
  those before a restart. Use `GOO_EPOCHS` as a total epoch target
  and optional `GOO_STEPS` as an absolute update limit. Stop at
  whichever comes first.
- `GOO_SAVE_STATE` writes one coordinated training file on rank
  zero at the end and optionally every `GOO_SAVE_EVERY` updates.
  Save after a successful step. Store a versioned format, settings,
  source identities, model weights, AdamW state, epoch, total step
  and each worker's byte offset and row count. Gather only small
  cursor values for the checkpoint. Leave prefetched records on
  disk. Preserve tied weight storage. This deterministic workload
  uses no random sampling or dropout.
- `GOO_RESUME` loads a trusted distributed training file on each
  rank. Verify inputs, world size, training settings, weights,
  optimizer state and cursors before continuing. Resume each worker
  at its next byte, including at EOF. Use the same input paths and
  unmodified files. A new limit may extend a run. A shorter limit
  than the completed work is invalid. The state path can also be
  the resume path.
- Use a single writer for the final standalone model. Keep all
  input, model output and state files distinct except for replacing
  the resume file with its next state. Publish each file by atomic
  replacement. On failure keep the last successful checkpoint and
  any prior final output. Treat files as separate commits. Transport
  or worker failures still require group shutdown and recovery.

## Alternatives and costs

Sending batches to rank zero adds communication and duplicates the
input. Replaying the prefix on every restart costs time proportional
to all earlier records. Binary offsets give a bounded restart cost
on seekable local files. A short shard does some extra work on
ignored labels to keep the same number of gradient reductions.

## Compatibility

The existing single-process commands, checkpoint readers and file
formats stay unchanged. The new training state is separate from the
standalone output. Use the latter for inference or a new run. This
workflow requires the original worker count and shard order. It
does not provide elastic membership, a shuffle policy or GPU training.

## Verification

Compare with independent PyTorch on unequal shards, ignored labels,
uneven microbatches and multiple epochs. Interrupt in the middle of
an epoch and switch between bytecode and native executables. Verify
subsequent examples, loss, parameters and optimizer moments. Check
saved tokenizers, scheduled rates, FP32 and BF16, empty files,
invalid input on one worker, incompatible state, path conflicts,
atomic saves, group cleanup and installed packages.

## Open questions

How should worker-local shuffling and reassignment of shards work
when the worker count changes?

## Decision and evidence

Implemented [worker-local reads](../workloads/byte_lm/src/shard_batches.goo)
and [coordinated recovery](../workloads/byte_lm/src/parallel_state.goo).
Each worker resumes at its next record and participates until the
longest shard ends. Only rank zero publishes files. A writer failure
is reported to all workers before the next update.

Both directions of the [launcher example](../workloads/byte_lm/README.md#restart-on-separate-json-lines-files)
matched uninterrupted training on all 18 parameters and all AdamW
states after four updates, eight rows and 42 scored tokens.
[Independent checks](../tests/parallel_restart.py) matched each
of six updates on three model configurations, with restarts in
both epochs. They included an empty shard, BF16, saved tokenizers,
corrupt state, aliases, late record errors and interrupted writes.
Both installed wheel types passed on CPU with Gloo.
