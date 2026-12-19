# RFC 0162 · Training from JSON Lines

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Streaming training](0155-streaming-training.md), [process inputs](0158-process-inputs.md), [JSON](0160-json.md), [streaming records](0161-streaming-lines.md)

## Problem

Training data often arrives as JSON records with text and metadata. Feeding
such a file to the plain text sampler teaches the model to predict field
names and JSON punctuation. Extracting a separate corpus requires another
program, extra disk space and agreement on how to join the documents.

## Guide

Save the following as `train.jsonl`.

```json
{"id":1,"text":"the sun rises"}
{"id":2,"text":"over the sea"}
{"id":3,"text":"the moon sets"}
```

Inspect the shard on any Goo target. Then train with a Python installation
that has CPU PyTorch, using the same settings for bytecode and native
Linux. The native compiler needs Clang and CPython development headers.

```sh
goo run examples/jsonl_stats.goo -- train.jsonl
GOO_CORPUS=train.jsonl GOO_CORPUS_FORMAT=jsonl GOO_SAMPLER=stream GOO_STEPS=3 goo run workloads/byte_lm -t python
GOO_CORPUS=train.jsonl GOO_CORPUS_FORMAT=jsonl GOO_SAMPLER=stream GOO_STEPS=3 goo run workloads/byte_lm -t native
```

The inspector prints the following counts.

```text
train.jsonl
valid=3 rejected=0 text_bytes=38
```

Each document adds one newline. The trainer sees 41 bytes and 25
next-byte windows in one pass. The first three updates use batches of
16, 9 and 16 windows. Both commands print the fixed probe loss before
and after training. The exact values depend on the PyTorch installation.

A record such as `{"body":"another sentence"}` has no `text` member.
Use `GOO_TEXT_FIELD=body` for a shard whose records all use that key,
or rename the key in the input. Run the inspector on default-field
records to see multiple failures at once.

## Rules

- `GOO_CORPUS_FORMAT=text` preserves the existing behavior, including
  the embedded corpus and text file context manager. Never infer a
  format from a filename. Reject other formats except `jsonl`.
- JSON Lines requires a nonempty `GOO_CORPUS` path. Read with
  `std::json::read_lines`. Each record must be an object with a string
  member named by `GOO_TEXT_FIELD`, default `text`. Use a literal,
  nonempty key. Additional fields are ignored after parsing.
- Normalize CRLF and CR inside the field to LF. Encode the field as
  UTF-8 and append exactly one LF for every record, even an empty field
  or one that already ends with a newline. A missing final newline in
  the file has no effect on the training sequence.
- The same record mapping supplies both samplers. Random sampling loads
  the complete token list, as for text. Sequential sampling holds one
  record and a bounded packing buffer. `GOO_CHUNK_CHARS` retains its
  range of 1 through 65536, default 4096. In JSON Lines mode it caps
  bytes passed to the window packer at a time. It does not truncate
  documents or change the line reader's 64 KiB file reads.
- Contexts can cross records within one pass. Newlines are ordinary
  vocabulary bytes. Keep the 16-byte context, the last partial batch
  and the fixed probe from RFC 0155. Start a fresh record cursor only
  when a subsequent update needs another pass. No window crosses a pass
  boundary. The complete sequence must have at least 17 bytes.
- Stop at the first consumed malformed record, missing or wrongly typed
  field or file error. Report the path, one-based line and reason.
  A JSON offset counts UTF-8 bytes within the line. No final checkpoint
  is written on failed training. Streaming can finish before a later
  malformed record. Eager loading validates the entire input.
- Keep the existing CUDA graph restriction for sequential sampling.
  The input mapping runs on the host, independently of the device,
  optimizer and precision chosen for the model.

## Alternatives and costs

A dedicated separator token would change the vocabulary and model
weights. A newline is compatible with the byte model and can also be
present in ordinary text. Training windows can include the end of one
document and the beginning of another. A sampler that isolates documents
would change the number and order of examples.

Preprocessing to a plain text file amortizes parsing over many passes.
Reading records directly avoids the extra file but repeats parsing each
pass. Large individual records still cost memory up to the line limit.

## Compatibility

This changes an opt-in mode of the sample trainer. No language syntax,
standard library, file ABI, model shapes or checkpoint keys change.
The default corpus, device and sampler stay the same.

## Verification

Compare real CPU batches, labels, example counts and optimizer updates
with a whole-file reference. Compare saved state dictionaries on the
CPython and native hosts. Cover custom keys, Unicode, escaped newlines,
CRLF, empty fields, missing terminators, multiple passes, short batches
and both samplers. Check malformed JSON, invalid UTF-8, missing data,
late failures and an oversized line. Run a shard larger than 16 MiB
without materializing the entire input.

## Open questions

Compressed shards, per-document boundaries, distributed input and
resuming partway through a record are separate design choices.

## Decision and evidence

Implemented with one [document cursor](../workloads/byte_lm/src/documents.goo)
for both samplers. A newline preserves the model vocabulary and makes
the training bytes easy to reproduce independently. Both CPU hosts
reported fixed probe loss going from 5.7504 to 5.2572 for the
[guide shard](../workloads/byte_lm/train.jsonl) with PyTorch 2.15.0.

The [whole-file reference](../tests/streaming.py) checks inputs, labels,
token counts and checkpoint tensors, including a pass and a restart
over more than 16 MiB of records. It also checks early termination,
late errors and preservation of the previous checkpoint. The
[streaming benchmark](../scripts/benchmark_streaming.ts) compares 383
updates on equivalent text, compact records and padded records. See
the [training guide](../workloads/byte_lm/README.md#train-from-json-lines)
for observed process memory on both hosts.
