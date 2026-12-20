# RFC 0203 · Evaluate completion predictions on held-out records

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Held-out evaluation](0172-held-out-evaluation.md), [prompt and completion records](0200-prompt-completion-records.md), [fine-tuning](0202-supervised-fine-tuning.md)

## Problem

Training loss averages predictions from a changing model on examples
it can memorize. A project needs to check one fixed model on separate
examples. The ordinary text evaluator would score the prompts and
the JSON representation as well as the answers. For conditional
prediction we need an explicit completion mask.

## Guide

With PyTorch on CPU, run the following in a fresh directory at the
repository root. Give the held-out file its own path.

```sh
mkdir -p target/records
printf '%s\n' '{"prompt":"x=","completion":"x"}' '{"prompt":"y=","completion":"y"}' >target/records/train.jsonl
printf '%s\n' '{"prompt":"z=","completion":"z"}' >target/records/held.jsonl
GOO_STEPS=4 GOO_SAVE_STATE=target/records/base.pt goo run workloads/byte_lm -t python
GOO_EVAL_RECORDS=target/records/held.jsonl GOO_EPOCHS=2 goo run workloads/byte_lm -t native -- \
  fine_tune target/records/base.pt target/records/train.jsonl target/records/tuned.pt
goo run workloads/byte_lm -t python -- score_records target/records/tuned.pt target/records/held.jsonl
```

An installed module can also evaluate a live model.

```python
import byte_lm as lm

model = lm.load_model("target/records/tuned.pt")
stats = lm.evaluate_records(model, "target/records/held.jsonl", batch_size=2)
assert stats["rows"] == stats["tokens"] == stats["batches"] == 1
print(stats["correct_rows"], stats["correct_tokens"], stats["loss"])
```

An empty completion is invalid. Pointing `GOO_EVAL_RECORDS` at the
training file, including through a link, fails before an update.

## Rules

- Add `evaluate_records(model, path, batch_size=16, prompt_field="prompt",
  completion_field="completion", vocab=b"")` to `byte_lm`. Return a
  Python dictionary on success. Goo callers receive `Result<PyObject, str>`.
  Translate record and settings errors to `ValueError` in Python and
  propagate Python exceptions unchanged.
- Use the same bounded reader, field selection, byte-pair boundaries,
  masking, right padding, file order and short final batch as
  `fine_tune`. Accept an explicit vocabulary following the text
  collator rules. Enforce batch size 1 through 4,096, a nonempty
  file, and at least one scored token per row.
- Report integer `rows`, `batches`, `tokens`, `correct_tokens` and
  `correct_rows`. Count only nonignored labels. Compare each token
  with the largest logit using the first ID in a tie. Give each
  prediction the true preceding tokens. A row is correct if all
  its supplied completion labels are correct. No implicit stop token,
  additional generation or comparison of decoded strings.
- Report `loss` as cross entropy in natural logarithms summed over
  the scored tokens in double precision and divided by `tokens`.
  Reject nonfinite results. Padding, the length of the prompt and
  batch boundaries add no labels or averaging weights.
- Use the existing evaluation guard. Disable autograd and autocast,
  enter evaluation mode, restore all module training flags and the
  Torch CPU and active-device random generators on success or
  exception. Leave gradients, parameters and optimizer state intact.
- `score_records MODEL RECORDS` loads a trusted model or full checkpoint
  and prints one JSON object with the six fields. Use `GOO_DEVICE`,
  `GOO_BATCH_SIZE`, `GOO_PROMPT_FIELD` and `GOO_COMPLETION_FIELD`.
  The model supplies the vocabulary. This command writes no files.
- For `fine_tune` only, a nonempty `GOO_EVAL_RECORDS` requests a full
  pass after each epoch, before publication. Use the same field
  names, tokenizer and batch size. Require a distinct file from the
  base, training data and output, including links. Report the epoch
  and validation metrics separately. Keep the same final model as a
  run without validation. Preserve existing output on any failure.

## Alternatives and costs

Greedy generation tests what a model produces after an early mistake
and can test stopping. A single forward pass scores all supplied
labels with the same context as training at lower cost. Comparing
whole rows is stricter than comparing individual labels. Both metrics
depend on tokenizer boundaries, so keep vocabulary and split fixed.

## Compatibility

This adds a Python and Goo API and a command on both Python hosts.
Default fine-tuning, the text evaluator, training state, portable
targets and model format are unchanged.

## Verification

Check independent unpadded PyTorch predictions, forced ties, valid
padding IDs, changing batch sizes, Unicode, BPE, malformed inputs and
model recovery. Compare parameters after training with and without
validation. Exercise both hosts and an installation. Run a controlled
held-out experiment with multiple seeds and disjoint examples.

## Open questions

Selecting an epoch automatically, early stopping and decoded answer
metrics need separate criteria.

## Decision and evidence

Implemented [the shared input pass](../workloads/byte_lm/src/records.goo)
and [completion scoring](../workloads/byte_lm/src/record_score.goo).
[Independent tests](../tests/record_score.py) match unpadded PyTorch
predictions, including forced ties, real zero tokens, uneven rows,
byte-pair boundaries, tied and kernel models. Exceptions restored
the model's mixed training modes, random state and existing gradients.
Validation between epochs left every learned parameter unchanged on
both hosts. Installed clients matched the command output.

The [disjoint copying experiment](../workloads/byte_lm/README.md#compare-predictions-on-unseen-letter-pairs)
gave 15, 16 and 16 correct test rows out of 16 with three seeds.
One test token was wrong despite perfect validation accuracy. This
controlled experiment uses short prompts with the same template.
