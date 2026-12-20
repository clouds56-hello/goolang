# RFC 0208 · Low-rank fine-tuning of frozen transformers

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Layer recomputation](0198-activation-checkpointing.md), [standalone models](0201-standalone-models.md), [supervised fine-tuning](0202-supervised-fine-tuning.md), [epoch selection](0206-fine-tuning-epoch-selection.md), [Python arithmetic](0207-python-arithmetic.md)

## Problem

Full AdamW fine-tuning allocates gradients and two moment tensors
for every trained parameter. Projects adapting a model to a small
set of records may prefer to train fewer weights. An inference
client should still be able to open the resulting model with the
existing loader.

## Guide

Choose a rank for the two feed-forward projections of every
transformer layer. In a fresh directory, run the following on CPU
with PyTorch.

```sh
mkdir -p target/low_rank
printf '%s\n' '{"prompt":"x=","completion":"x"}' '{"prompt":"y=","completion":"y"}' >target/low_rank/train.jsonl
printf '%s\n' '{"prompt":"z=","completion":"z"}' >target/low_rank/valid.jsonl
GOO_STEPS=4 GOO_LAYERS=2 GOO_SAVE_STATE=target/low_rank/base.pt goo run workloads/byte_lm -t python
GOO_LORA_RANK=4 GOO_LORA_ALPHA=8 GOO_EPOCHS=3 \
  GOO_EVAL_RECORDS=target/low_rank/valid.jsonl GOO_SELECT_EPOCH=best \
  goo run workloads/byte_lm -t native -- \
  fine_tune target/low_rank/base.pt target/low_rank/train.jsonl target/low_rank/tuned.pt
goo run workloads/byte_lm -t python -- score_records target/low_rank/tuned.pt target/low_rank/valid.jsonl
```

For two layers, width 32 and feed-forward width 64, rank 4 trains
1,536 values. A rank of 33 exceeds the input width of the first
projection and fails. Omit the adapter settings for ordinary training.

## Rules

- Only the `fine_tune` command reads `GOO_LORA_RANK` (default zero)
  and `GOO_LORA_ALPHA` (default the requested rank). Zero rank keeps
  full-model training. For a positive rank `r` require
  `r <= min(width, ff_width)`. An explicit alpha requires a positive
  rank. Require a positive finite scale `alpha / r`.
- Load the same trusted checkpoint or standalone base. Freeze every
  original parameter, including biases, norms, attention, embeddings
  and output projection. For each layer in order, adapt `linear1`
  then `linear2`. Each projection with original weight `W` of shape
  `[out, in]` gets two independent trainable factors `A` of shape
  `[r, in]` and `B` of shape `[out, r]`. Match the weight's device and
  dtype. Initialize `A` uniformly between `-1 / sqrt(in)` and
  `1 / sqrt(in)` using the run's seeded PyTorch generator. Initialize
  `B` to zero. Keep the original bias.
- For each training call, add `(alpha / r) * B(A(x))` to the frozen
  linear output using two bias-free projections. Start with the same
  predictions as the base. Give AdamW only the factors, ordered by
  layer and projection with `A` before `B`. Report the rank, number of
  trainable values and total original parameters (shared weights
  counted once). Continue to apply the existing learning rate,
  precision, clipping, microbatch, recomputation and batching rules.
- Training hooks must be removed on success and failure. Keep them
  active during backward, including recomputation. Validate and
  export with ordinary linear weights `W + (B @ A) * (alpha / r)`
  computed without autocast or gradient tracking. Restore the original
  parameter objects before another epoch. This gives the validation
  pass the same model as an inference client. Separate low-rank and
  merged products can round differently.
- Apply the existing validation, best-epoch selection and finite
  parameter checks to the merged model. A failed run must preserve
  the previous output. The original model file remains unchanged.
  The output is a standard standalone model, including tokenizer,
  tied weights and kernel variant where present. Further tuning
  starts with fresh factors or the ordinary full optimizer.

## Alternatives and costs

The two projections train `2 * layers * rank * (width + ff_width)`
values. Large ranks can erase the savings. The original weights
remain resident. Gradients through later layers, optimizer steps,
hook calls and temporary merged weights also cost time and memory.
Report actual optimizer tensor sizes separately from total process
memory. A merged file still includes the full model. A portable
adapter file would need to identify and validate the matching base.

## Compatibility

The default training mode, inference API and file formats remain
unchanged. Both Python hosts can train and score the model. A
Python-free package gains no dependency on PyTorch.

## Verification

Compare a separate PyTorch implementation, including the first
zero-factor gradient, later gradients, updated weights, AdamW
state, frozen originals and merged logits. Exercise both model
variants, tied storage, byte-pair data, short batches, clipping,
recomputation, validation, failures and installed use. Report
parameter counts, optimizer storage and results with multiple seeds
on disjoint splits.

## Open questions

Other target projections, reusable adapter-only exports and
optimizer restarts are independent extensions.

## Decision and evidence

The [trainer](../workloads/byte_lm/src/adapters.goo) now trains the
two feed-forward projections per layer and publishes merged weights.
An [independent implementation](../tests/low_rank.py) matched
initial factors, gradients, AdamW state, merged weights and logits.
Checks covered both hosts, FP32 and BF16, kernels, tied embeddings,
saved tokenizers, recomputation, selection and failure cleanup.

[Measurements](../workloads/byte_lm/README.md#measure-optimizer-state-and-accuracy)
on two small CPU tasks found rank 4 used 12,320 bytes of AdamW
tensors against 274,552 for full tuning. It predicted zero or one
of 16 unseen pairs exactly in copying and 13 to 16 in letter
shifting after copying. Full tuning had lower loss for every seed
and remains the default.
