# RFC 0172 · Held-out evaluation

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Streaming batches](0155-streaming-training.md), [JSON Lines](0162-jsonl-training.md), [restartable training](0171-training-state.md)

## Problem

A decreasing loss on the same training probe says little about
performance on unseen text. Validation should count each prediction
once, including when a file ends partway through a minibatch. Running
a check should leave the next training update unchanged.

## Guide

Train on the embedded sample and score a separate UTF-8 file.

```sh
printf 'abcdefghijklmnopq' > validation.txt
GOO_EVAL_CORPUS=validation.txt GOO_STEPS=5 GOO_EVAL_EVERY=3 goo run workloads/byte_lm -t python
```

The trainer reports validation loss, perplexity and **16 tokens** at
steps 3 and 5. The first byte provides context for the first prediction.
Use `-t native` for the same workload on Linux. Keep the validation and
training data separate. Pointing both paths at the same file is an
error. The caller is responsible for checking for duplicate content.

Python users can also call a compiled `byte_lm` library or extension
from the directory containing `validation.txt`.

```python
import byte_lm

model = byte_lm.create_model("cpu")
report = byte_lm.evaluate(model, "validation.txt", "text", "text", 1024)
print(report["tokens"], report["batches"])
```

```text
16 1
```

## Rules

- With no `GOO_EVAL_CORPUS` there is no validation work. A nonempty
  path selects a separate held-out file. Reject aliases of any
  training input, weights or restart path. Use `GOO_EVAL_FORMAT`
  (`text` or `jsonl`, default `text`) and `GOO_EVAL_TEXT_FIELD`
  (default `text`) independently of training. Reuse the bounded read
  size `GOO_CHUNK_CHARS`, even for a random training sampler.
- Evaluate after the last update. A positive `GOO_EVAL_EVERY` also
  evaluates at each multiple of that global step interval. Zero is
  the default. Limit the interval to 2,147,483,647 and require an
  evaluation file for a positive interval. Count a final multiple
  once. Periodic validation runs inside the training timer, outside
  any graph capture. Final validation runs outside the timer. Saving
  and scoring use the same completed update.
- The public Goo function `evaluate(model: PyObject, path: str,
  format: str, field: str, chunk_size: i32) -> PyObject` returns a
  Python dictionary with `tokens`, `batches`, `loss` and `perplexity`.
  It accepts a byte language model and a separate file, without
  reading the trainer's environment. The caller can use either model
  variant and the current device. Keep PyTorch and Python imports
  explicit. No changes to Wasm or the portable standard library.
- Make one sequential pass in bounded memory. Use the training
  normalization, document separators and 16-byte context. Require
  at least 17 bytes. Never shuffle, rewind or draw a training batch.
  For each byte after the first, predict it from up to 16 preceding
  bytes. Score all predictions in the first window and only the final
  prediction of each subsequent overlapping window. Index positions
  from zero within each window. No wraparound.
- For `N` normalized bytes, count exactly `N - 1` predictions. Compute
  [cross-entropy](https://docs.pytorch.org/docs/2.15/generated/torch.nn.CrossEntropyLoss.html)
  in natural logarithms, sum per-token losses with double-precision
  accumulation and divide by the total token count. Perplexity is
  the exponential of that mean. Count each nonempty batch once.
- Use [evaluation mode](https://docs.pytorch.org/docs/2.15/generated/torch.nn.Module.html#torch.nn.Module.eval)
  with gradients and autocast disabled. Preserve model parameters,
  existing gradients, per-module training flags, CPU and selected CUDA
  random state and the surrounding gradient and precision contexts.
  Restore modes on exceptions and invalid input too. Evaluation
  never advances the training sampler or optimizer.
- Both hosts report invalid options, short input and malformed JSON
  Lines, including the failed record's line number. File and model
  exceptions propagate. Keep the existing training probe.

## Alternatives and costs

Averaging batch means overweights a short final batch. Scoring every
label in overlapping rows counts interior bytes repeatedly and mixes
short and long contexts for the same target. Non-overlapping blocks
are cheaper but restart the context every 16 bytes. Sliding by one
gives a reproducible score using the full context available to this
model, at the cost of extra computation. A cached decoder can be
considered separately.

## Compatibility

Validation is opt-in. Its settings can change between restarts. The
existing state format, training loss and inference weights stay
compatible. The new Python entry point extends the workload API.

## Verification

Compare against independent single-position predictions, including a
short final batch and a file of exactly 17 bytes. Check varied read
sizes, normalization, Unicode and JSON Lines. Compare continuous,
periodically evaluated and resumed training on both hosts. Inspect
module flags, gradients, generators and parameters before and after
success, malformed input and model failures. Run both model variants
and verify the Python entry point.

## Open questions

Multiple validation splits, distributed aggregation and faster
decoding can follow separately.

## Decision and evidence

Implemented in the [Goo evaluator](../workloads/byte_lm/src/evaluation.goo).
A [single-pass reader](../workloads/byte_lm/src/stream.goo) distinguishes
the end of input from errors without advancing the training stream.
Scoring each predicted byte once gives independent counts across
different read sizes. See the [trainer guide](../workloads/byte_lm/README.md#evaluate-held-out-text)
for a runnable example.

The [CPU comparisons](../tests/evaluation.py) checked per-byte losses
against independent PyTorch predictions for both model variants in
bytecode and extension builds. They exercised 17-byte and partial
batches, Unicode, JSON Lines, three read sizes and exception cleanup.
Periodic checks and restarts left subsequent training unchanged with
random, sequential and shuffled batches. The bytecode and native
trainers produced the same scores. CUDA hardware was unavailable.
