# RFC 0227 · Restart rotary training inside an epoch

**Status** Implemented
**Opened** 2026-12-20
**Related work** [epoch loop](0218-python-training-epoch.md), [epoch checkpoints](0222-rotary-training-command.md), [sampling](0225-rotary-sampling.md), [streaming](0226-rotary-streaming.md)

## Problem

An epoch can be too large for a scheduled job. Losing an entire
epoch after a failed read or a preemption makes that worse. The
streaming sampler can reconstruct any individual shuffle group by
number. Use this to continue from an optimizer boundary without
loading earlier batches or embedding training examples in the
checkpoint.

## Guide

Start with the files from the [streaming example](../workloads/rotary_train/README.md#stream-a-collection-of-files).
Use a fresh output to stop at update five, after fifteen training
batches. The next batch is the fourth in its shuffle group.

```sh
export CUDA_VISIBLE_DEVICES=""
export GOO_EPOCHS=2 GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=4
export GOO_CORPUS_FORMAT=shards GOO_SAVE_STATE=target/stream/partial.pt
GOO_MAX_UPDATES=5 GOO_SAVE_EVERY=2 target/release/goo run workloads/rotary_train -t python -- target/stream/train.json target/stream/held_out.md
GOO_RESUME="$GOO_SAVE_STATE" target/release/goo run workloads/rotary_train -t native -- target/stream/train.json target/stream/held_out.md
```

The first process saves at updates 2, 4 and 5, including a final
save even though 5 is odd. Passing `GOO_MAX_UPDATES=4` to the
second command fails before training. Omitting the limit lets
training continue to the end of the second epoch. Both hosts need
the same CPython and PyTorch environment.

## Rules

### Stop and save

- In `stream` and `shuffle` modes accept two optional decimal
  integers from 0 through 2,147,483,647. Zero or absent disables
  each option. Reject positive values in `random` mode, whose
  global permutation has different recovery requirements.
- `GOO_SAVE_EVERY` saves after every multiple of that many global
  optimizer updates. A positive interval requires `GOO_SAVE_STATE`.
  Preserve the ordinary save after each completed validation.
- `GOO_MAX_UPDATES` is an absolute ceiling on completed updates
  over the lifetime of the run. Stop at this count or after
  `GOO_EPOCHS` total epochs, whichever comes first. At the end
  of an epoch, finish validation before stopping. Within an
  epoch, print the stopping point and save once if the output
  path is set, even between periodic saves. Do not run an extra
  validation. With no save path a short run can measure training
  without producing a file.
- Both options can change when resuming. Reject a cap earlier than
  the saved progress. An equal limit loads and checks the state
  without another batch, update, validation or save. A partial epoch
  must fit inside the requested number of epochs.
- Publish only after a successful optimizer step and gradient cleanup.
  Never cut through a group of accumulated batches. The epoch's
  last update can use a short group. Only save that update as a
  complete epoch after successful validation. Keep the last
  published file intact on any failure.
- Preserve the existing Python `train_epoch` contract. In particular
  `on_update` still receives group statistics with gradients visible.
  Share the underlying Goo loop. Give Goo callers a way to continue
  from additive metrics and to observe the state after gradients
  have been cleared. Preserve the original per-batch summation
  order for cross-entropy.

### Continue

- Keep complete epoch checkpoints at version 1, with the same
  settings, fields and meanings. Use `goo.rotary_train` version 2
  specifically for a partially trained epoch. The old reader
  must reject it rather than treating it as a complete epoch.
  A successful validation returns to version 1.
- In version 2, keep `settings`, `model`, `optimizer`, `cpu_rng`
  and any `cuda_rng`. The top-level `epoch` counts validated
  training epochs and `updates` counts global optimizer steps.
  Store a `partial` dictionary in place of both completed reports.
  Its `updates`, `batches`, `rows`, `tokens`, `correct` and
  `loss_sum` apply only to the in-progress epoch. Store the
  undivided floating-point loss sum exactly. The row count is
  also the zero-based index of the next row in sampler order.
  Save neither cached rows nor pending gradients.
- Check progress and the normal settings, model, AdamW and RNG
  fields before installing them. Require a streaming sampler,
  a positive partial step count below the epoch length, and
  consistent global step, batch, row and exact target counts.
  Reconstruct the number of targets in an incomplete shuffled
  group from file lengths and its seeded permutation. Require
  nonnegative finite loss, integral counts and plausible correct
  predictions. The checkpoint remains a trusted input.
- A resumed iterator starts at the next logical row. Rebuild
  the active shuffle group when needed, including any earlier
  rows in that group. No prior group is collated again. Keep
  the full bounded startup digest scan. Use a separate generator
  for PyTorch's iterator startup draw when continuing a partial
  epoch. Normal new epochs and validation retain the original
  generator draws. Never repeat the initial evaluation.
- The generation command can use weights from either checkpoint
  version. It still takes no optimizer or corpus inputs.

## Alternatives and costs

A saved shuffle buffer would increase checkpoint size and copy
corpus bytes into another file. Saving a seed and a logical offset
allows a single bounded reread at the price of reconstructing that
group. Saving only mean loss and token count can change the final
mean after rounding. Keeping the original sum avoids this. Every
save serializes all model and optimizer tensors. Use an interval
that balances save time against lost updates.

## Compatibility

Both hosts keep the original CLI and the default epoch behavior.
The [byte trainer](../workloads/byte_lm/README.md#resume-training)
uses `GOO_STEPS` for additional steps. The rotary trainer uses
`GOO_MAX_UPDATES` for an absolute limit to match `GOO_EPOCHS`.
No distributed coordination or preemption handler is introduced.

## Verification

Compare saved state after every update and the remaining inputs,
gradients, AdamW tensors, reports and generator states with a
continuous run. Cover offsets inside a group and at group and
epoch boundaries, final short groups, changed limits, invalid
progress, failed writes, a failed validation and old checkpoints.
Exercise streaming and shuffle, both hosts, CPU and available
CUDA. Resume the documented two-file run and generate from a
partial checkpoint.

## Open questions

Should a future reader support fast restarts from a separately
verified, immutable dataset without reading all input bytes again?

## Decision and evidence

Implemented. [Progress](../workloads/causal_epoch/src/training.goo)
keeps the original sums and offers a Goo callback after gradient
cleanup. The Python client still sees the gradients in its update
hook. [The command](../workloads/rotary_train/src/checkpoint.goo)
checks the requested ceiling and reconstructs the next row from
the completed update count and sampler order.

The [documented run](../workloads/rotary_train/README.md#stop-at-an-optimizer-update)
restarted at row 120, the fourth batch in a shuffle group, and
matched all fields after 92 updates. Two longer strict BF16 tests
interrupted the second epoch at global updates 49 and 67. Switching
hosts in each direction reproduced every saved field on that
device. Final loss was 2.794524 on CPU and 2.795295 on CUDA.

The [tests](../tests/rotary_updates.py) compare each remaining input,
gradient, AdamW update, loss, report and random state after a
restart at every nonfinal step. They passed on CPU and CUDA with
sequential FP32 and shuffled FP32 and BF16 input. A failed write,
an optimizer exception and a failed validation all left the last
published state usable. Both hosts also generated from a partial
checkpoint. Existing installed Python epoch clients passed.

In the [34 GiB sparse test](../tests/rotary_memory.py), restoring
at row 48 fetched the group starting at byte offset 2,048, then
the next group at 4,096. Peak process RSS through three steps
was 649,448 KiB. The second launch took 29.42 seconds including
the full digest scan.
