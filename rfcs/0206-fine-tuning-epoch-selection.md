# RFC 0206 · Select a fine-tuning epoch by validation loss

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Pretraining checkpoint selection](0195-best-validation-state.md), [standalone models](0201-standalone-models.md), [fine-tuning](0202-supervised-fine-tuning.md), [held-out records](0203-completion-evaluation.md)

## Problem

In a short fine-tuning run, training loss fell from 5.59 to 5.00 while
validation loss rose from 5.29 to 5.32. A user choosing the first epoch
would have to repeat training or save separate models. An error in a
later epoch should also leave the previously published model available.

## Guide

Use a fresh directory and hold back records for choosing the epoch.
Reserve a separate test set for final reporting.

```sh
mkdir -p target/select
printf '%s\n' '{"prompt":"x=","completion":"x"}' '{"prompt":"y=","completion":"y"}' >target/select/train.jsonl
printf '%s\n' '{"prompt":"z=","completion":"z"}' >target/select/valid.jsonl
GOO_STEPS=4 GOO_SAVE_STATE=target/select/base.pt goo run workloads/byte_lm -t python
GOO_SELECT_EPOCH=best GOO_EVAL_RECORDS=target/select/valid.jsonl GOO_EPOCHS=2 \
  goo run workloads/byte_lm -t native -- \
  fine_tune target/select/base.pt target/select/train.jsonl target/select/chosen.pt
goo run workloads/byte_lm -t python -- score_records target/select/chosen.pt target/select/valid.jsonl
```

Compare the selected epoch in the training log with the validation
reports. The one-row split illustrates the mechanics. It is too small
for judging whether training improves generalization.

Setting `GOO_SELECT_EPOCH=best` without `GOO_EVAL_RECORDS` fails before
the first update. Set the validation path or use `last`.

## Rules

- For `fine_tune BASE RECORDS OUTPUT`, accept `GOO_SELECT_EPOCH=last`
  (default) or `best`. An explicit unknown value is an error. Keep
  pretraining, generation, scoring and model APIs unchanged.
- With `last` preserve existing behavior, including optional validation.
  With `best` require a distinct validation file under the
  [record evaluation rules](0203-completion-evaluation.md#rules).
  Continue all requested updates and epoch reports. Do not score the
  initial model or use test data in the selection.
- After each completed epoch rank its fixed model by the validation
  loss over all completion labels. Use the full finite value from
  `evaluate_records`. A strict decrease wins. Keep the earliest
  epoch in a tie. Leave training, precision, schedule, random state
  and optimizer history independent of the current winner.
- Stage each improvement as a standalone model in a private directory
  beside the output. Preserve the tokenizer, architecture, parameter
  sharing and model variant. Only the currently selected epoch must
  survive between updates. Validate weights before saving, including
  the final model even if an earlier epoch won.
- After all epochs succeed, replace the output in one operation.
  Report `selected epoch N` with the winning one-based epoch number.
  A failed update, invalid record, changed input detected by the
  existing checks, nonfinite score, failed save or failed replacement
  aborts publication. Clean temporary files on normal or exceptional
  exit. As with other saves, a process kill may leave temporary files.
- The output remains a standalone model for inference or a new
  optimizer. There is no fine-tuning restart state. Keep rejecting
  pretraining checkpoint options including `GOO_BEST_STATE`.

## Alternatives and costs

Keeping the winner in RAM adds a model-sized allocation throughout
training. Writing improvements costs disk space and time per save.
Staging beside the output keeps publication on the same filesystem.
Budget room for a temporary standalone model alongside any existing
output, plus the usual CPU copy during serialization. Running every
epoch keeps the same training budget. Early stopping is separate.

## Compatibility

This opt-in setting applies to both Python hosts. It requires no new
model fields or portable runtime support. Existing `fine_tune` commands
and their output stay the same when the setting is absent.

## Verification

Compare the selected weights with separate training prefixes. Check
full validation precision, exact ties, earlier and later winners,
default output and unchanged training reports on both hosts. Exercise
installed use, raw bytes, byte-pair tokens, tied weights, invalid
options and files, failures after an improvement and cleanup after
write errors.

## Open questions

An explicit patience rule and restartable fine-tuning would each
need a contract for saved training state.

## Decision and evidence

Implemented [epoch selection](../workloads/byte_lm/src/fine_tune.goo)
with one private candidate and a final rename. The [comparison](../tests/epoch_selection.py)
matched separately trained checkpoints and independent PyTorch losses.
On both hosts the byte model selected epoch 1 and the tied byte-pair
model with kernels selected epoch 3 of 3. Checks covered exact ties,
a difference of 1e-12, nonfinite values, changed inputs and failed
writes after a candidate was saved. A fresh wheel client also matched
the selected validation score.

The [disjoint copying experiment](../workloads/byte_lm/README.md#compare-predictions-on-unseen-letter-pairs)
selected epoch 128 of 128 with all three seeds on both CPU hosts.
Test scores were unchanged. The option remains off by default.
