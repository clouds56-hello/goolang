# RFC 0253 · Score held-out completions

**Status** Implemented
**Opened** 2026-12-20
**Related work** [byte completion evaluation](0203-completion-evaluation.md), [Llama directories](0246-local-llama-directories.md), [supervised examples](0251-rotary-completion-training.md), [selected projection](0252-project-scored-positions.md)

## Problem

A single token-weighted validation loss cannot tell a project which
answers improved. Comparing candidates for a prompt requires the
conditional log probability of each candidate. A project should be
able to evaluate an existing model before training, check a partial
run, or score a new dataset after fine-tuning, without performing
any updates.

## Guide

Run the [training example](0251-rotary-completion-training.md#guide)
and compare two possible answers to the same prompt.

```sh
printf '%s\n' '{"prompt":[5,2],"completion":[6,4]}' \
  '{"prompt":[5,2],"completion":[3,4]}' > target/pairs/choices.jsonl
GOO_LOSS_CHUNK_SIZE=3 goo run workloads/rotary_train -t python -- \
  score_pairs target/pairs/run.pt target/pairs/choices.jsonl target/pairs/scores.jsonl
cat target/pairs/scores.jsonl
```

Expect two rows and four scored tokens. A higher `log_probability`
means the model assigns greater probability to the whole supplied
answer. A lower `loss` means better mean prediction per token.
These rankings can differ for answers of different lengths. An
empty answer is invalid.

A Python data loader can use the compiled [loop](../workloads/causal_epoch/README.md)
directly. The following example needs PyTorch and the compiled
[decoder](../workloads/rotary_lm/README.md).

```python
import torch
import causal_epoch
import rotary_lm

torch.manual_seed(42)
model = rotary_lm.make_decoder(8, width=16, heads=2, layers=1)
batch = {"input_ids": torch.tensor([[5, 2, 6, 4], [5, 2, 3, 4]])}
batch["labels"] = batch["input_ids"].clone()
batch["labels"][:, :2] = -100
rows = []
report = causal_epoch.score_completions(model, [batch], on_batch=rows.extend, loss_chunk_size=3)
assert len(rows) == report["rows"] == 2 and report["tokens"] == 4
assert rows[0]["row"] == 1 and rows[1]["row"] == 2
```

## Rules

- Provide `score_completions(model, batches, on_batch=None,
  loss_chunk_size=128)` in the Goo training loop and both Python
  builds. Reuse the causal batch convention, including unshifted
  labels, `-100` and masks on both sides of a transition. Require a
  positive chunk size and the same hidden forward and independent
  projection as RFC 0252. Reject an empty iterator or any row without
  at least one scored token.
- Compute full-vocabulary cross-entropy only for scored positions.
  Promote low-precision scores to FP32. Keep FP64 logits in FP64.
  Sum per-token losses in FP64. Reject nonfinite losses. A correct
  token has the highest logit, breaking ties by lowest ID. Use the
  true previous tokens throughout. No generation or automatic stop
  rule runs during scoring.
- After each batch call the optional observer once with a list of
  plain dictionaries in input order. Each contains a one-based
  `row` across batches, `tokens`, `correct_tokens`, `exact`,
  `log_probability` and `loss`. The log probability is the sum of
  natural log probabilities of the scored labels conditioned on
  preceding inputs. Loss is its negative divided by scored tokens.
  Exact means every supplied scored label was predicted correctly.
  Include an explicit stop ID to count predicting it.
- Return `batches`, `rows`, `tokens`, `correct_tokens`,
  `correct_rows` and the overall token-weighted `loss`. Keep totals
  independent of the observer's mutations. An exception stops the
  traversal. Already delivered observer calls cannot be withdrawn.
  Run in evaluation mode without autograd. Preserve previous
  submodule modes, existing gradients and PyTorch CPU and initialized
  CUDA generator states on return or error.
- Add `score_pairs MODEL INPUT OUTPUT` to the rotary command.
  Accept a packed training checkpoint at an update or epoch
  boundary. Restore a compact adapter with its checked
  `GOO_INIT_LLAMA`. Also accept a local Llama safetensors directory
  as `MODEL` to score the base before training. Use the existing
  local directory context rules in that case. Score in FP32.
- Use the JSON Lines and field rules of RFC 0251, respecting the
  decoder's maximum length and vocabulary. A recorded tokenizer
  requires the same file digest for IDs and text. Otherwise allow
  an explicit tokenizer and validate its assignments. Keep the
  configured prompt and completion field names independent of the
  training files. Use `GOO_BATCH_SIZE` (default eight), a positive
  `GOO_LOSS_CHUNK_SIZE` (default 128), `GOO_DEVICE` and
  `GOO_DETERMINISTIC`. Scoring always selects scored positions.
- Write one JSON object per row to `OUTPUT`. Print the summary as
  one JSON object with an extra `tokenizer_verified` Boolean that
  indicates whether a checkpoint digest was checked. Keep model,
  input, tokenizer, base files and output separate, including links.
  Publish a private file by replacement after all writes succeed.
  Preserve prior output on invalid data, interrupted work or write
  failure. Use bounded batches and the existing temporary ID files.
  The portable and Wasm targets are unchanged.

## Alternatives and costs

A generation comparison is useful for open-ended prompts. It
does not directly give a candidate's probability once a greedy
prediction diverges. This interface measures conditional scores.
A full dense observer could derive the same statistics but would
hold a vocabulary vector for every prompt position. Keeping only
per-token results and one projection chunk bounds score storage.
The decoder still needs the full attention context.

## Verification

Compare every record with an independent unpadded Python reference
on uneven examples and verify summaries across chunk and batch
sizes. Include ties, token zero, explicit stop tokens, a learned
copy task, mixed text and ID rows, partial checkpoints, compact
adapters, local directories, both hosts, CPU and available CUDA.
Test modes, pending gradients, random states, interrupted observers,
bad labels and protected output. Run both guides.

## Open questions

Ranking policies and metrics for sampled answers remain separate
decisions. A user can group the ordered output by original prompt.

## Decision and evidence

Implemented the [scoring loop](../workloads/causal_epoch/src/scoring.goo)
and [command](../workloads/rotary_train/src/score.goo) to compare
answers without training. The guide produced four scored labels,
two correct tokens and a mean loss of 1.625941 on CPU. Both hosts
wrote identical files.

[Independent checks](../tests/rotary_scoring.py) on CPU and CUDA
compared per-row log probabilities with FP64 log-softmax and
gather. Both hosts passed masks, unequal lengths, ties, nonfinite
scores, mixed precision, observer errors, submodule modes, pending
gradients and random state checks. The
[pair tests](../tests/rotary_pairs.py) covered complete and partial
weights, compact adapters, a local BPE tokenizer and a synthetic
copy task with all 32 answers correct. Invalid inputs, late output
interruption and failed replacement preserved prior output.
[Directory tests](../tests/rotary_directory_training.py) also
matched the original Transformers model on local single and
sharded safetensors files.
