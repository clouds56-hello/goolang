# RFC 0202 · Supervised fine-tuning from JSON Lines

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Prompt and completion records](0200-prompt-completion-records.md), [standalone models](0201-standalone-models.md), [learning rates](0185-learning-rate-schedules.md)

## Problem

A project with an existing model and a file of supervised examples
needs to update the model using the answers as labels. Loading every
example before starting limits dataset size. Concatenating the records
can accidentally teach the model to predict prompts or use the previous
answer as context. Reusing a full checkpoint's optimizer and data cursor
would also pick up an unrelated training run.

## Guide

Use PyTorch and a fresh directory. Here each line is an independent
example. The space at the end of the prompt and the newline at the end
of the answer are significant.

```sh
mkdir -p target/answers
cat >target/answers/train.jsonl <<'JSONL'
{"prompt":"sky: ","completion":"blue\n"}
{"prompt":"grass: ","completion":"green\n"}
{"prompt":"fire: ","completion":"red\n"}
{"prompt":"snow: ","completion":"white\n"}
JSONL
export GOO_DEVICE=cpu
GOO_STEPS=8 GOO_SAVE_STATE=target/answers/base.pt goo run workloads/byte_lm -t python
GOO_EPOCHS=128 GOO_BATCH_SIZE=4 goo run workloads/byte_lm -t native -- \
  fine_tune target/answers/base.pt target/answers/train.jsonl target/answers/answers.pt
GOO_STOP_ID=10 goo run workloads/byte_lm -t python -- generate target/answers/answers.pt "sky: "
```

An empty completion such as `{"prompt":"sky: ","completion":""}`
is an error. Choose another output path to preserve an earlier model.
With the bytecode wheel installed, the same command is available as
`python3 -I -m byte_lm fine_tune BASE RECORDS OUTPUT`.

## Rules

- Load `BASE` with `load_model`. Accept a trusted standalone model or
  a full training state. Preserve the architecture, weight sharing and
  any attached vocabulary. Require raw bytes or a saved GBPE tokenizer.
  Use the selected device, set training mode and start fresh AdamW
  state. Ignore any previous optimizer, stream position and step.
- Stream a local UTF-8 file using `std::json::read_lines`. Follow its
  line, size, syntax and object rules. Require at least one record
  per epoch. Select two distinct nonempty string fields, named by
  `GOO_PROMPT_FIELD` and `GOO_COMPLETION_FIELD`, defaulting to
  `prompt` and `completion`. Ignore unrelated metadata. Missing, empty
  or nonstring fields and blank or malformed lines are errors. Report
  the failing line or batch range, starting at one.
- Use the [text batch rules](0200-prompt-completion-records.md).
  Preserve input order, prompt boundaries, whitespace and Unicode.
  Enforce 2 MiB of selected bytes per batch and the existing row,
  padded position and model context limits. Bound retained examples
  by the current batch. Do not combine rows across an epoch boundary.
  Reopen the same unchanged file for each epoch. No shuffling.
- One AdamW update per batch, including any final short batch. Use
  `GOO_EPOCHS` from 1 to 2,147,483,647, default 1. Reuse the trainer's
  defaults and validation for `GOO_DEVICE`, `GOO_SEED`, `GOO_BATCH_SIZE`,
  `GOO_MICRO_BATCH_SIZE`, `GOO_PRECISION`, `GOO_LOSS_LAYOUT`,
  `GOO_ACTIVATION_CHECKPOINTING`, `GOO_MAX_GRAD_NORM` and the
  [learning-rate settings](0185-learning-rate-schedules.md). Count
  updates across epochs from one. Report completed updates, rows,
  scored tokens and mean completion loss weighted by the number of
  scored labels for each epoch.
- The three paths must be nonempty and distinct, including links.
  Use only the positional output. Reject conflicting restart, state
  saving, graph replay and non-AdamW optimizer requests. The base
  supplies dimensions and tokenizer. Other pretraining options such
  as `GOO_STEPS` and `GOO_CORPUS` have no effect on this command.
- Publish a standalone model only after the last successful epoch.
  Fail on nonfinite training loss or final parameter values. Preserve
  any existing destination and both inputs on failure. Keep one
  writer per path. Interrupted runs start again from the original
  model. There is no fine-tuning restart format in this proposal.

## Alternatives and costs

An existing Python loop can use the text collator and customize its
sampler. A whole-file Python dataset uses more memory. This command
trades flexibility for a bounded sequential read and a fixed optimizer.
Padding is efficient for groups of similarly sized records. The
training loss is an average of predictions from different updates.
Use a separate held-out set to assess generalization.

## Compatibility

This adds a command for the bytecode and hosted native workloads.
The existing training invocation, generation, export, checkpoint
formats and portable data tools remain compatible. The kernel model
still requires `train_ops`.

## Verification

Compare every parameter with an independent PyTorch loop using raw
and fitted vocabularies. Exercise tied weights, both hosts, partial
batches, multiple epochs, activation checkpointing, accumulation,
clipping, schedules, limits and custom fields. Check failed writes,
path aliases, late invalid input and nonfinite values. Run the guide
and an installed client, and compare generation after reloading.

## Open questions

Validation on separate records, shuffled orders, exact restarts and
parameter-efficient training can follow independent proposals.

## Decision and evidence

Implemented the [command](../workloads/byte_lm/src/fine_tune.goo)
using a shared text collator. The [independent reference](../tests/fine_tune.py)
matched every FP32 parameter and token-weighted training report after
three epochs of full and partial batches. The checks exercised both
hosts, raw and byte-pair tokenizers, shared weights, the kernel model,
BF16, micro batches, recomputation, a schedule and clipping.
Late invalid rows, aliases, nonfinite values and a failed write all
preserved prior output. The installed bytecode command trained a BPE
model which both installed targets reloaded successfully.

In the [four-answer check](../workloads/byte_lm/README.md#fine-tune-on-json-lines)
loss fell from 5.12694025 to 0.01512390 over 128 updates. Both starting
formats gave identical weights with a fresh optimizer. All four
answers matched after the source files were removed. These are
training examples, so held-out predictions remain a separate check.
