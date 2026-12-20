# RFC 0251 · Train on independent prompt and completion records

**Status** Implemented
**Opened** 2026-12-20
**Related work** [byte model fine-tuning](0202-supervised-fine-tuning.md), [packed training](0228-rotary-token-ids.md), [tokenizer support](0250-rotary-text-generation.md), [causal batches](../workloads/causal_epoch/README.md)

## Problem

In an instruction dataset a long prompt can precede a short, useful
answer. Training on the entire stream scores prompt tokens and can
also teach the end of one answer to predict the next prompt. We
want to keep the prompt visible to attention, learn from each
completion and resume at the same optimizer update.

## Guide

Select `pairs` for both files. This small example needs PyTorch.
The IDs could come from an existing Python project's chat template.

```sh
mkdir -p target/pairs
cat > target/pairs/train.jsonl <<'DATA'
{"prompt":[1,2,3],"completion":[4]}
{"prompt":[1,5],"completion":[6,7,4]}
{"prompt":[2],"completion":[3,4]}
DATA
printf '%s\n' '{"prompt":[5,2],"completion":[6,4]}' > target/pairs/valid.jsonl
export GOO_CORPUS_FORMAT=pairs GOO_EVAL_FORMAT=pairs GOO_SAMPLER=stream
export GOO_BATCH_SIZE=2 GOO_ACCUMULATE=2 GOO_VOCAB_SIZE=8
export GOO_SAVE_STATE=target/pairs/run.pt GOO_EPOCHS=1
goo run workloads/rotary_train -t python -- target/pairs/train.jsonl target/pairs/valid.jsonl
```

Expect one update from six scored training tokens. The initial and
final evaluation reports each count two targets. With a local
`GOO_TOKENIZER` use text in either dataset.

```json
{"prompt":"The color of snow is","completion":" white."}
```

An empty completion or a pair longer than `GOO_CONTEXT + 1` fails.
Split long data deliberately or use a larger compatible context.

## Rules

- Require `GOO_CORPUS_FORMAT=pairs` and `GOO_EVAL_FORMAT=pairs`
  together with `GOO_SAMPLER=stream` or `shuffle`. Each split is a
  nonempty UTF-8 JSON Lines file. Use the Goo JSON rules for each
  line. Require an object containing `prompt` and `completion`. Use
  `GOO_PROMPT_FIELD` and `GOO_COMPLETION_FIELD` to select different
  nonempty distinct names. Ignore other fields. Reject a blank
  record, a missing field or a type error with the file and line.
- A row contains two strings or two arrays of nonnegative integer
  IDs. Both must produce at least one ID. Check the model vocabulary
  and, when supplied, tokenizer assignments for both fields. Mixed
  rows in a dataset are allowed. A row may not mix the two forms.
- Text requires `GOO_TOKENIZER`. Preserve whitespace and encode
  each field independently with no implicit padding, truncation,
  separator, template, start or stop ID. Pass
  `add_special_tokens=False` for both fields. Explicit markers or
  integer lists can carry the project's desired policy. This fixes
  the label boundary even when a tokenizer could merge across it.
- Concatenate the fields within a row. Right pad IDs with zero and
  exclude padding from attention. Use unshifted `labels` with `-100`
  for every prompt and padding position. The existing causal loss
  shifts once. The final prompt position predicts the first
  completion ID. Each real completion token contributes once to
  training and validation totals, accuracy and loss. Normalize
  accumulated gradients by the total scored tokens in the update.
- Validate both files before updates. Spool IDs as four-byte words in
  private temporary files for this invocation. Keep cumulative ID and
  completion counts per row. Build one bounded group at a time with
  the existing sampler order, epoch seeds and partial batches.
  Discard the temporary files on exit including validation failure.
  Use the existing host temporary directory selection.
- Fingerprint the original bytes and the encoded rows with their
  boundaries. Keep field selections, tokenizer digest when present,
  and the pairs format in checkpoint settings. The model operates
  on packed IDs for generation. Check the actual completion count of
  a resumed prefix, including a partially consumed shuffle group.
  A restart rebuilds the temporary files and rejects changes to the
  selected data or tokenization. File paths can change.
- Support dense and adapter training, loss chunking, mixed precision,
  update and epoch checkpoints, and generation from either stage.
  Run on both Python hosts with the existing PyTorch backend. The
  portable parser and Wasm remain unchanged.

## Alternatives and costs

A Python collator can already supply masked batches. The direct Goo
command also handles validation, shuffling, resume and export for
a project without a Python driver. A temporary index and spool
require about sixteen bytes of counts per row and four bytes on
disk per token, plus working memory for the current groups and
records. They avoid retaining all tokens in memory or repeatedly
encoding the dataset for each epoch. Large inputs need temporary
disk capacity and a preprocessing pass on restart.

## Compatibility

The mode is opt-in. Byte streams, packed ID files, manifest semantics
and their previous checkpoints retain their existing formats. New
pair checkpoints carry the information needed for restart. They
use the existing generation and export commands.

## Verification

Check the guide and real local tokenizers. Compare exact batch
contents, attention, labels, scored positions, logits, gradients,
AdamW updates, metrics and generated IDs against independent Python
references. Cover uneven prompt and answer lengths, token zero,
incomplete groups, shuffle, every update restart, dense and low-rank
weights, both hosts and CPU and available CUDA. Reject invalid
rows and changed inputs without damaging previous output. Check
temporary file cleanup on success and failure.

## Open questions

This interface accepts a single pair per row. Multi-turn role masks
and packing independent examples into a shared attention block are
separate decisions.

## Decision and evidence

Implemented [pair preparation](../workloads/rotary_train/src/pairs.goo)
and [sampling](../workloads/rotary_train/src/windows.goo). Explicit
record boundaries preserve the prompt as context and let each
completion token contribute once, even after a shuffled restart.

On CPU and an RTX 3080 Ti the [reference tests](../tests/rotary_pairs.py)
matched 19 batches and six updates, including masks, shifted
targets, gradients, AdamW, metrics and every update restart.
They covered FP32 shuffle and BF16 sequential training with shared
weights and block recomputation. Rank-three adapters agreed with
an independent dense loss reference and generated the same eleven
IDs. Both hosts resumed partial checkpoints. A local BPE tokenizer
kept the answer separate where a joint encoding would merge it
with the prompt. Validation and temporary file failures preserved
the existing checkpoint.

The [guide](../workloads/rotary_train/README.md#train-on-prompt-and-completion-pairs)
ran with a three-token vocabulary. On a separate synthetic copy
task the trained model generated both answer tokens for all 32
held-out prompts on each device after 60 updates.
