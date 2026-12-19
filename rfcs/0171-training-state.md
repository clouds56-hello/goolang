# RFC 0171 · Restartable training

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Streaming](0155-streaming-training.md), [JSON Lines](0162-jsonl-training.md), [shuffling](0164-shuffled-training.md), [tensor checks](0170-checked-tensors.md)

## Problem

Saving the final model weights lets a Python program do inference.
Continuing an interrupted run also requires optimizer moments, random
state and the next training examples. Replaying the entire stream to
find those examples gets more expensive as training progresses. The
sampler may even be halfway through a shuffled group.

## Guide

Run the first five updates on the CPU with Goo bytecode. Save after
every pair of updates and at the end. Continue with the native program
for eleven more updates using the same default seed and embedded text.

```sh
GOO_SAMPLER=shuffle GOO_STEPS=5 GOO_SAVE_EVERY=2 GOO_SAVE_STATE=run.pt goo run workloads/byte_lm -t python
GOO_SAMPLER=shuffle GOO_STEPS=11 GOO_RESUME=run.pt GOO_SAVE_STATE=run.pt GOO_CHECKPOINT=weights.pt goo run workloads/byte_lm -t native
```

The first run saves steps 2, 4 and 5. The second reports
`resuming training from step 5` and finishes with
`saved training state at step 16`. A Python inference client can still
load `weights.pt` as the model's state dictionary.

`GOO_RESUME=weights.pt` fails because it contains only weights. Supply
the training file instead. Load only files you trust, even with
[restricted loading](https://docs.pytorch.org/docs/2.15/generated/torch.load.html).
Training state can include examples from the corpus. Protect it like
the source data.

## Rules

- `GOO_STEPS` counts additional updates. Continue the global count for
  reporting, saving and resuming. Keep the original fixed loss probe
  and labels across invocations. Resuming consumes no extra batch.
- `GOO_SAVE_STATE` writes a restart file at the end. An optional
  `GOO_SAVE_EVERY` between 1 and 2,147,483,647 also saves at multiples
  of that many completed updates. Zero disables intermediate saves.
  A positive interval requires an output path. Include intermediate
  saves in training time. Exclude loading and the final save.
- `GOO_RESUME` loads a trusted training file before any updates. It
  can also be the destination. With no save path, leave it untouched.
  Keep `GOO_CHECKPOINT` for weights only. Reject collisions between
  outputs and corpus files, or between weights and restart files,
  including aliases of existing files. Write each output through a
  temporary file on the same filesystem and replace it only after a
  successful save. New output files use owner-only permissions on
  Linux. Replacement is per file. There is no cross-file
  transaction or power-loss guarantee.
- Store a versioned dictionary of tensors and ordinary Python values
  using PyTorch's [state dictionaries](https://docs.pytorch.org/tutorials/beginner/saving_loading_models.html).
  Load on CPU with `weights_only=True`. Include the model, AdamW state
  when applicable, global step, probe and labels, CPU generator and,
  on CUDA, the generator for the selected device. Clipped SGD has no
  mutable optimizer state. Construct fresh modules before restoring
  generators. Rebuild CUDA graphs with fresh warmup on each invocation.
- Check format version, model, optimizer, precision, actual device,
  graph mode, seed, sampler, shuffle group size, corpus format and
  selected JSON field. Identify embedded text by version. For a file
  compare resolved path, size and nanosecond modification time.
  This is a guard against accidental changes. Use the same immutable
  data, software and hardware throughout a run. Reject a mismatch
  before saving. Report malformed state as an error.
- The random sampler reconstructs its in-memory rows and continues
  drawing from the restored generator. Both streaming samplers save
  the unread blocks and tail with their overlap, pass state and reader
  position. Keep text [positions](https://docs.python.org/3.14/library/io.html#io.TextIOBase.tell)
  opaque. For JSON Lines, store the buffered line reader, current line
  number and unread bytes of the decoded document. Reopen readers
  on resume. The chunk size may change.
- Shuffling also requires the Goo generator state and any partially
  consumed group with its permutation and next offset. Bound streaming
  work and memory for restoration by the model, read and group limits,
  independent of the completed step count and corpus length.
- Keep all training and serialization logic in Goo. Bytecode and native
  programs use the same file format with a compatible Python and
  PyTorch environment. No change to portable targets or package ABIs.

## Alternatives and costs

Saving a step number and replaying all earlier draws or reads keeps
the file small at the cost of growing restart times. Serializing live
modules, closures and readers would couple the format to a particular
host. Explicit state also lets Python users inspect a saved run.
The costs are more disk space, metadata checks and synchronization
when saving accelerator tensors. Exact arithmetic across devices or
library versions is outside this contract.

## Verification

Compare continuous and split CPU runs in both host orders. Check every
saved weight, optimizer tensor, generator, probe and sampled batch,
including a short final group, rewind, broken-up multibyte text and
JSON Lines spanning read boundaries. Change chunk sizes across saves.
Exercise model and optimizer variants, FP32 and BF16, interrupted
writes, malformed and incompatible state, conflicting paths and
unchanged weights-only output. Check CUDA separately on hardware.

## Open questions

Content fingerprints, sharded input cursors, distributed training
and asynchronous writes each need their own compatibility rules.

## Decision and evidence

Implemented for the [byte language model](../workloads/byte_lm/README.md#resume-training).
The [checkpoint code](../workloads/byte_lm/src/checkpoint.goo) stores
the model and optimizer alongside an explicit
[sampler cursor](../workloads/byte_lm/src/cursor.goo). The first
prototype used Python byte strings for unread input. Restricted
loading rejected a serialized byte string on PyTorch 2.15. Representing
the data as CPU `uint8` tensors retained restricted loading without
adding a NumPy dependency.

The [CPU tests](../tests/resume.py) matched twelve continuous and
split runs, including both host orders, FP32 and BF16, AdamW and
clipped SGD, text and JSON Lines, read-size changes and pass boundaries.
They compared actual batches, probe, state dictionaries, generators
and the next update. A simulated write failure preserved the old file.
An interrupted fifth update resumed from step 4 at the saved reader
position and matched all nine uninterrupted updates. A
[CUDA replay check](../tests/replay.py) is available separately.
Physical CUDA execution was unavailable during this review.
