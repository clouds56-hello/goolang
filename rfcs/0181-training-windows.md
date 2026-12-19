# RFC 0181 · Training context and batch size

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Byte windows](0168-byte-windows.md), [training state](0171-training-state.md), [packed token IDs](0174-packed-token-ids.md), [transformer dimensions](0180-transformer-dimensions.md)

## Problem

A project migrating a model often has to preserve its sequence length
and choose a batch size that fits the device. The training example
fixes both at 16. Longer windows also make it expensive to build a
separate copy of the overlap for every group from one large read.

## Guide

Run from the checkout. Take eight training sequences per update, each
with 64 input tokens and 64 shifted labels. Hold out a second file.

```sh
GOO_CONTEXT=64 GOO_BATCH_SIZE=8 GOO_STEPS=4 GOO_SAMPLER=shuffle \
  GOO_CORPUS=docs/targets.md GOO_EVAL_CORPUS=docs/macros.md \
  GOO_SAVE_STATE=windows.pt goo run workloads/byte_lm -t python
```

This saves state at step 4 and reports validation loss on all but the
first byte of the validation file. To continue, keep the settings,
add `GOO_RESUME=windows.pt` and select the desired additional updates.
Changing the context to 32 is an incompatible restart.

An installed [Python client](../workloads/byte_lm/README.md#run-from-a-python-environment)
can create a short model and prepare the same input and label views.

```python
import byte_lm

model = byte_lm.create_transformer("cpu", {"context": 3})
rows = byte_lm.token_windows(b"abcde", "u8", 256, 3, "cpu")
assert rows.tolist() == [[97, 98, 99, 100], [98, 99, 100, 101]]
inputs, labels = rows[:, :-1], rows[:, 1:]
assert byte_lm.logits(model, inputs).shape == (2, 3, 256)
assert labels[1].tolist() == [99, 100, 101]
```

Three bytes cannot supply the label for a three-token context. Provide
at least four bytes or choose a shorter context.

## Rules

- `GOO_CONTEXT` sets the number of positions from 1 to 8192.
  `GOO_BATCH_SIZE` sets the number of training rows per full update
  from 1 to 4096. Both default to 16. Bound the product of batch size
  and shuffle depth through their individual limits. The user still
  needs enough device memory for activations, attention and logits.
- The two transformer constructors accept `context` in their options.
  Size learned positions accordingly. Accept input lengths from one to
  that capacity. `model_config` adds `context` for a nondefault length.
  Keep the existing vocabulary, shape and device checks.
- `token_windows(data, format, vocab_size, context, device)` converts
  raw bytes, unsigned 16-bit little-endian IDs or unsigned 32-bit
  little-endian IDs using `u8`, `u16le` or `u32le`. Reject incomplete
  words, invalid IDs and files with fewer than `context + 1` IDs.
  Return overlapping `torch.long` rows with one storage slot per ID.
  Preserve `sequences`, `byte_sequences` and `packed_sequences`.
- For a file with `n` IDs there are `n - context` window starts.
  Sample with replacement for random training. Take consecutive groups
  of `batch_size` for streaming. Shuffle groups of
  `batch_size * GOO_SHUFFLE_BATCHES` using the existing generator.
  Keep a short last batch, restart the stream at EOF and keep shard
  boundaries intact. Timing counts actual input tokens processed.
- Buffer one read plus the unfinished group and overlap. Produce
  blocks on demand. Avoid reserving one full context per possible
  start in a chunk or expanding all rows of a shuffle group when
  copying it between CPU and device. One chunk is at most 65,536
  characters, extracted JSON bytes or packed IDs. JSON parsing retains
  its existing per-record bounds.
- Evaluate a file by scoring every label after the first ID once.
  Score early prefixes using the first row and the last prediction
  of every row, including the one-position case. Reset at each shard.
  The trainer uses its batch size. Preserve `evaluate` with the default
  row count and offer `evaluate_batched(model, path, format, field,
  chunk_size, batch_size)` for explicit control.
- Save nondefault context length and batch size with the resolved
  settings. Validate both during restart, including when a different
  batch size gives the same shuffle group size. Check the saved probe,
  rows, shuffle position and queued input against those settings.
  Read size may change across a restart. Preserve the existing wire
  representation of queued bytes, probe tensors and shuffle rows.

## Alternatives and costs

A single knob for tokens per update cannot distinguish longer context
from more independent examples. Explicit sizes expose both memory costs.
Dense masks scale quadratically with sequence length. The input buffer
can stay compact even when the model needs substantial accelerator
memory. Separate microbatch execution could reduce peak training memory.

## Compatibility

Prior runs, constructors, tests and checkpoints use the original
16-by-16 defaults. A model with a different position count needs
compatible weights. Full training still requires PyTorch on bytecode
or native hosts. The public Wasm and portable standard library
interfaces stay unchanged.

## Verification

Compare actual IDs, shifted labels, token counts and final weights to
independent references at unequal lengths and batch sizes. Check long
and one-token contexts, partial groups, rewinds, shards, JSON Lines,
packed IDs, evaluation across read sizes and failures at invalid
bounds. Check continuous and interrupted training with both variants,
two optimizers and both Goo hosts. Confirm default checkpoint
compatibility and bounded input memory for many small batches.

## Open questions

Gradient accumulation, padding for variable lengths in the same batch
and positional encoding alternatives remain separate decisions.

## Decision and evidence

Implemented with [compact stream buffers](../workloads/byte_lm/src/stream.goo)
and [restart checks](../workloads/byte_lm/src/cursor.goo) for shared
tokens and shuffle position. The saved representation remains readable
when older devices materialized dense rows. A previous 16-by-16
checkpoint resumed at step 1 and matched the old step 9 state exactly.

[Model and sampler tests](../tests/windows.py) compare both hosts with
independent PyTorch predictions and updates across file boundaries,
including a one-token context. [Reader tests](../workloads/byte_lm/src/checks.goo)
exercise one-ID reads and an 8,192-token overlap. The
[64-token example](../workloads/byte_lm/README.md#choose-context-length-and-batch-size)
produced identical continuous and resumed checkpoints on CPU.
