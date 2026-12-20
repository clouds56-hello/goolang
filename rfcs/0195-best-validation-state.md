# RFC 0195 · Select a checkpoint by validation loss

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Training state](0171-training-state.md), [held-out evaluation](0172-held-out-evaluation.md), [generation](0186-token-generation.md)

## Problem

A training run can overfit before the last update. Keeping the latest
state makes a restart cheap but can lose a better model. Watching the
printed loss and copying a file by hand can also mix a score with a
different step's weights, optimizer or stream cursor.

## Guide

On a CPU host with PyTorch, keep a second full checkpoint for the
lowest held-out loss. Both files can be used for generation or
resumed with the same training settings.

```sh
mkdir -p target/selection
printf 'the sun sets over a quiet sea.\n' > target/selection/held_out.txt
export GOO_DEVICE=cpu GOO_EVAL_CORPUS=target/selection/held_out.txt
export GOO_EVAL_EVERY=4 GOO_BEST_STATE=target/selection/best.pt
export GOO_SAVE_STATE=target/selection/latest.pt
GOO_STEPS=8 goo run workloads/byte_lm -t python
GOO_STEPS=4 GOO_RESUME="$GOO_SAVE_STATE" goo run workloads/byte_lm -t native
goo run workloads/byte_lm -t python -- generate "$GOO_BEST_STATE" "the sun"
```

The latest state ends at step 12. The best state contains the model
from step 4, 8 or 12. Setting only `GOO_BEST_STATE` without a validation
corpus is an error. Give `GOO_BEST_STATE` its own file, distinct from
`GOO_SAVE_STATE`, `GOO_CHECKPOINT`, `GOO_RESUME` and all data inputs.

## Rules

- `GOO_BEST_STATE` is an optional path. Absent or empty keeps existing
  behavior and file contents. Require `GOO_EVAL_CORPUS` when enabled.
  Support the existing formats, optimizers, samplers, tokenizer and
  models. Reject aliases including symlinks, hard links and manifest
  entries before training. Use the existing same-filesystem atomic
  replacement for each file. Require a single writer per path.
- Evaluate at the existing global cadence and once on the last update.
  Consider every actual validation report, including the end of a
  partial run. An interval of zero compares only final reports.
  Interrupting at a step outside the cadence adds that one candidate.
  Compare at the same steps when testing reproducibility.
- Use the unrounded mean cross-entropy per held-out prediction. Prefer
  a strictly smaller finite loss. Keep the first winner on an exact
  tie. Skip nonfinite scores with a diagnostic and leave the previous
  selection intact. Without a finite score there is no new best file.
  Do not select on perplexity or the training probe.
- Write a full state at the winning update, including its optimizer,
  generator states and next sampler position. Retain the ordinary
  weights-only output and latest full restart state independently.
  A save due on a validation step includes the new comparison record.
  When selection is enabled, evaluate before publishing that step's
  state. Individual files are atomic. There is no transaction across
  output paths. Existing files can be replaced on the first improvement.
- After the first winner, store `best_validation` at the top level
  in both full states while selection is enabled. Record the winning
  step, loss, prediction count and validation dataset identity (format,
  selected field and the existing resolved file metadata, including
  shard entries). Keep model configuration and optimizer settings
  independent of validation. Record no output paths.
- With selection enabled, resume the comparison from the supplied
  state. Require matching validation identity and a valid finite,
  nonnegative score, positive token count and an integer winning
  step from 1 through the state's completed step. A state without
  this field starts a new comparison. The evaluation interval can
  change. Treat datasets as immutable during a run.
- The saved record supplies the threshold. Do not read a previous
  output file implicitly. When relocating a run, copy the earlier
  best file too. A new best path receives a file only if the run
  improves. Restarting with selection disabled ignores the record
  and omits it from new states. Inference ignores the record.
  Use only trusted checkpoint inputs.

## Alternatives and costs

Saving just model weights makes it harder to resume from the winner,
especially with a custom tokenizer. Saving every candidate uses
unbounded storage. A second full state takes more space and adds
writes on improvement. Validation cost depends on the chosen cadence.
Repeated model selection on one validation file can bias estimates of
generalization. Reserve a separate test set for final evaluation.

## Compatibility

This opt-in changes the Goo training workload on Python bytecode
and hosted native Linux. It uses the existing PyTorch checkpoint
reader and writer and requires no changes to kernels, standalone
data preparation, Wasm or language syntax.

## Verification

Train on CPU and independently determine the minimum observed loss.
Compare both full checkpoints with control runs. Cover restarts,
partial intervals, exact ties, nonfinite scores, candidate identity,
shuffled cursors, packed IDs, installed clients, conflicting paths,
malformed metadata and changed validation inputs. Generate from and
resume the chosen checkpoint. Measure a reproducible run where the
winner can precede the last update.

## Open questions

Early stopping, retention of multiple winners and distributed checkpoint
publication are separate policies.

## Decision and evidence

Implemented [score selection](../workloads/byte_lm/src/selection.goo)
and [checkpoint publication](../workloads/byte_lm/src/checkpoint.goo).
The [CPU tests](../tests/best_validation.py) independently ranked the
eligible steps and checked both restarts, the matching optimizer,
sampler and RNG state, partial intervals, coincident periodic writes,
aliases, nonfinite scores, ties and failure recovery. The
[installed trainer](../tests/wheel_install.py) generated from the
selected file after the input files were removed.

In a [three-seed comparison](../workloads/byte_lm/selection.md),
validation selected steps 640, 576 and 576 out of 768. Each winner
improved the validation score and two improved the independent test
score. All six bytecode reloads reproduced the native validation
losses. The setting remains opt-in because validation and checkpoint
writes have a cost and the selected model can still overfit.
