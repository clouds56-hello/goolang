# RFC 0254 · Save a rotary model before the first update

**Status** Deferred
**Opened** 2026-12-20
**Related work** [rotary training](0222-rotary-training-command.md), [update restarts](0227-rotary-update-restarts.md), [adapters](0245-rotary-adapter-training.md), [scoring](0253-score-completions.md)

## Problem

The training command prints the initial validation loss. To score
particular answers or try several training runs from identical
weights, users also need the initial model. Repeating the seed in a
second implementation requires reproducing the construction order
of every parameter and adapter. The training command has the exact
weights, settings and random states available before its first update.

## Guide

Use `initialize TRAIN HELD_OUT` to run the normal setup and initial
validation, then write `GOO_SAVE_STATE`. Here the vocabulary has
eight entries. Use trusted local files and the same device for the
two training commands.

```sh
mkdir -p target/baseline
printf '%s\n' '{"prompt":[1,2],"completion":[3,4]}' > target/baseline/train.jsonl
printf '%s\n' '{"prompt":[2,3],"completion":[4,5]}' > target/baseline/valid.jsonl
export GOO_CORPUS_FORMAT=pairs GOO_EVAL_FORMAT=pairs GOO_SAMPLER=shuffle
export GOO_VOCAB_SIZE=8 GOO_CONTEXT=8 GOO_EPOCHS=1
export GOO_SAVE_STATE=target/baseline/start.pt
goo run workloads/rotary_train -t python -- initialize target/baseline/train.jsonl target/baseline/valid.jsonl
goo run workloads/rotary_train -t python -- score_pairs target/baseline/start.pt target/baseline/valid.jsonl target/baseline/scores.jsonl
GOO_RESUME=target/baseline/start.pt GOO_SAVE_STATE=target/baseline/end.pt \
  goo run workloads/rotary_train -t native -- target/baseline/train.jsonl target/baseline/valid.jsonl
```

Expect an epoch zero report for two targets and one scored row.
Resuming starts training at the first batch and prints an epoch one
report. Keep the initial file to compare new models on another set
of prompts. If `GOO_RESUME` is set, initialization fails. Unset it
to start a new experiment or drop `initialize` to resume one.

## Rules

- Reserve `initialize` only when the command has more than two
  arguments. An ordinary two-path invocation can still read a file
  called `initialize`. Require exactly two input paths after the
  command, a nonempty `GOO_SAVE_STATE` and an empty `GOO_RESUME`.
- Apply ordinary training checks to options, input identity, tokenizer,
  selected device and destination. Construct the same dense or adapted
  model and AdamW optimizer. Validate at epoch zero. Publish once
  through the existing temporary file and replacement path. Perform
  no training step. Update limits and periodic saves have no effect
  during this command. A failed setup or assessment leaves the
  destination unchanged.
- Use checkpoint version 3 for the initial state only. Use the same
  dense or adapter format, settings, parameters, optimizer groups
  and random state as a normal restart. Both `epoch` and `updates`
  are integer zero. Include the initial `validation` report. Omit
  `training` and `partial`. The optimizer's state dictionary must
  have no parameter entries.
- Resume validates these invariants, including validation counts
  against the input. Restore the saved random states and begin
  training without repeating epoch zero. Periodic and completed
  checkpoints retain their existing versions. Resuming an adapter
  still requires the original base.
- Scoring, generation and export accept the new version under
  their existing model and format checks. They do not need training
  data or optimizer state. Score files with the same precision and
  projection settings when comparing weighted losses.

## Alternatives and costs

A zero epoch count could request initialization, but it currently
reports an error. Zero maximum updates already means unlimited
training. A separate command keeps these meanings and prevents an
extra checkpoint write on every run. A saved dense initialization
takes roughly one model's worth of storage. A saved adapter retains
only its trainable factors alongside the restart metadata.

## Compatibility

The new command uses the PyTorch integration on CPython bytecode
and native executables. Wasm remains available for portable input
preparation. Existing version 1 and 2 snapshots retain their
original checks. Older trainers reject version 3. An ordinary
completed epoch after resume produces a version 1 file again.

## Verification

Compare initialized parameters with a separately seeded model and
scores with an independent loss calculation. Check that the first
update and a complete run match a fresh run, including on the other
host. Cover tied embeddings, adapters, both sampler families, CPU
and optional CUDA. Reject stale data, invalid progress, nonempty
moments, a missing output path, aliases and failed publication.

## Open questions

None for this command. Choosing a checkpoint based on validation
scores can be considered independently.

## Decision and evidence

Deferred after the project chose to prioritize interoperability
with existing Python packages. Revisit this if users need to resume
a Goo rotary training run from a saved, untrained model. The
proposed command and checkpoint version are unavailable.
