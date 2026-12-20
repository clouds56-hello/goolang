# RFC 0186 · Generate tokens from a trained model

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Training state](0171-training-state.md), [held-out evaluation](0172-held-out-evaluation.md), [token IDs](0174-packed-token-ids.md), [model dimensions](0180-transformer-dimensions.md), [Python defaults](0184-python-default-arguments.md)

## Problem

After training a language model, a project needs to inspect its
predictions in a new process. A client that reconstructs the layers
from the weight shapes alone can miss the number of attention heads
or pick the wrong activation. A sampling loop that changes model
modes or consumes the training generator also changes the next update.

## Guide

From a checkout with PyTorch, train for 256 steps and generate a
continuation on a different host. The example uses the embedded
training text. No access to that text is required during generation.

```sh
GOO_CONTEXT=32 GOO_LOSS_LAYOUT=flat GOO_STEPS=256 GOO_SAVE_STATE=run.pt goo run workloads/byte_lm -t python
GOO_STOP_ID=10 goo run workloads/byte_lm -t native -- generate run.pt "the sun"
```

The second command prints one JSON object containing the complete
text and its exact byte IDs. On CPU it continued `the sun` with
` sets over the sea.` and stopped at the first new newline byte (10).
Set `GOO_NEW_TOKENS` to change the 32-token budget. Sample from
a restricted distribution with `GOO_TEMPERATURE=0.8 GOO_TOP_K=16`.
Use `GOO_SEED` to repeat that draw on the same software and device.

With [the trainer installed](../workloads/byte_lm/README.md#run-from-a-python-environment),
call the same routines in a Python project. Keep an existing tokenizer
by supplying its IDs as a batch of rows.

```python
import byte_lm
import torch

model = byte_lm.load_checkpoint("run.pt")
prompt = torch.tensor([list(b"the sun")], dtype=torch.long)
ids = byte_lm.generate(model, prompt, max_new_tokens=12)
assert ids.shape == (1, 19)
assert torch.equal(ids[:, :7], prompt)
print(bytes(ids[0].tolist()).decode("utf-8", errors="replace"))
```

An empty row has no last token to predict from. Supply at least one
ID, for example the tokenizer's beginning-of-sequence ID. Pass IDs
as `torch.long` on the device that holds the model.

## Rules

- `load_checkpoint(path, device="cpu")` reads a full trainer state,
  validates its version and reconstructs the variant and dimensions
  from the saved settings. Apply implied defaults for old settings.
  Ignore training options, corpus, optimizer and generators. Kernel
  models require the corresponding `train_ops` module.
- `load_weights(path, options, variant="default", device="cpu")`
  takes an explicit model configuration for a plain weight dictionary.
  Use the same options as `create_transformer`. The caller must supply
  the original head count and variant. A compatible tensor shape alone
  cannot prove that these match.
- Use [restricted PyTorch loading](https://docs.pytorch.org/docs/2.15/generated/torch.load.html)
  and map storages on CPU before moving only the model to the requested
  device. Load only trusted files. Validate tensor types and names,
  FP32 weights, shapes and dense storage. Use
  [metadata-only construction and assignment](https://docs.pytorch.org/tutorials/recipes/recipes/module_load_state_dict_tips.html)
  to avoid creating a second set of random weights. Return the loaded
  model in evaluation mode. Leave existing generators and files alone.
- `generate(model, prompt, max_new_tokens=32, temperature=0.0, top_k=0,
  seed=42, stop_id=-1)` accepts a dense two-dimensional batch of
  equal-length integer rows on the model device. Require positive row
  and column counts, signed 64-bit elements and IDs inside the model
  vocabulary. Preserve all input rows. Return a fresh tensor of the
  same type and device containing the prompt followed by the output.
  Zero requested tokens gives an independent copy.
- Use the most recent context window, reset its positions to zero at
  the left edge and project only its last hidden state to vocabulary
  scores. Recompute the hidden states as the window advances. Never
  mix rows. Evaluate without gradients or autocast, restore each
  module's training mode even after an exception, and leave optimizer
  state, existing gradients and training random streams unchanged.
- Choose the largest score at zero temperature. At a positive finite
  temperature, draw one ID per row with probabilities proportional to
  `exp(score / temperature)` and a private seeded device generator.
  With `top_k=0` use the vocabulary. Otherwise restrict to the highest
  `k` scores. Require `0 <= k <= vocab_size`. Equal scores at a
  [top-k cutoff](https://docs.pytorch.org/docs/2.15/generated/torch.topk.html)
  can select different indices across runs. Make no cross-device or
  cross-version sampling guarantee.
- Allow 0 through 2,147,483,647 new tokens, subject to device memory.
  A seed is an integer from zero through 2^63 − 1. A stop ID is either
  `-1` for no stopping or a valid vocabulary ID. Look only at newly
  generated IDs for stopping. Repeat a finished row's stop ID while
  other rows are active. Stop the entire batch once all rows finish.
- The `generate STATE PROMPT` command takes a nonempty UTF-8 prompt,
  a full state for a 256-entry byte model and the generation settings
  above through `GOO_DEVICE`, `GOO_SEED`, `GOO_NEW_TOKENS`,
  `GOO_TEMPERATURE`, `GOO_TOP_K` and `GOO_STOP_ID`. Emit `ids` and
  `text` as JSON. Keep all bytes in `ids` and replace malformed UTF-8
  in `text`. Use the tensor API for arbitrary tokenizers. Skip training
  and all configured output paths in this mode.

## Alternatives and costs

A separate Python implementation can rely on the same weights but
would duplicate inference and model reconstruction. Recomputing
attention costs work on every generated token. Projecting only the
last position avoids allocating a vocabulary-sized row for each past
token. A cache of attention keys and values would need to account
for the model's learned absolute positions when a window slides.

## Compatibility

Keep training with no arguments, the checkpoint format, weight files
and existing entry points. Support bytecode, Linux native execution
and Python clients of either module type. The bytecode wheel can run
the command via `python3 -m byte_lm`. No portable ABI changes.

## Verification

Compare greedy and seeded continuations with independent PyTorch
predictions for both architectures, multiple layers, contexts shorter
than the prompt, varied vocabulary sizes, restricted draws, batched
stopping and zero length. Exercise malformed prompts and states,
exception cleanup, training-mode restoration and RNG independence.
Train on one host, reload on another, remove the corpus and test a
fresh wheel. Compare full states with weight-only loading.

## Open questions

Quantization, cached decoding, beam search and tokenizer-specific
detokenization are separate follow-ups.

## Decision and evidence

Implemented [loading](../workloads/byte_lm/src/inference.goo)
and [generation](../workloads/byte_lm/src/generation.goo) for both
models. [The reference client](../tests/generation.py) compares
independent predictions, seeded sampling, batched stopping and
context rollover. It checks failure cleanup, old checkpoint defaults,
unknown IDs and memory-free devices. [Installed clients](../tests/wheel_install.py)
ran generation after removing the training input.

The [guide](../workloads/byte_lm/README.md#generate-from-a-checkpoint)
uses 256 updates and stops at a newline. The earlier 64-update
example produced a repetitive continuation. Both CPU hosts reproduced
one of the four training lines with the revised example. This checks
memorization only. CUDA execution remains unverified here.
