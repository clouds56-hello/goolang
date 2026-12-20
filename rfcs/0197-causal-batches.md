# RFC 0197 · Variable-length batches for a causal language model

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Accumulation](0182-gradient-accumulation.md), [typed callbacks](0196-python-batch-callbacks.md)

## Problem

A Python project often already has a dataset of independent documents
or prompt and completion pairs. Concatenating the examples would let
the model predict the start of one example from the end of another.
A training loop needs batches that preserve those boundaries. It also
needs a way to omit prompts and padding from the training objective.

## Guide

Build `workloads/byte_lm` as a Python module. With the module and
PyTorch installed, pass a Goo callable to a standard data loader.

```python
from torch.utils.data import DataLoader
import torch
import byte_lm as lm

torch.manual_seed(42)
model = lm.create_model()
collate = lm.make_collator(model, pad_id=7)
rows = [[3, 4, 5, 6], [8, 7], [2, 1, 0]]
loader = DataLoader(rows, batch_size=2, collate_fn=collate, num_workers=0)
optimizer = torch.optim.AdamW(model.parameters(), lr=0.001)
for inputs, targets in loader:
  print(inputs.tolist(), targets.tolist())
  loss = lm.train_adamw(model, optimizer, inputs, targets)
  assert torch.isfinite(loss)

supervised = lm.make_supervised_collator(model)
inputs, targets = supervised([([3, 4, 5, 6], 2)])
print(inputs.tolist(), targets.tolist())
```

```text
[[3, 4, 5], [8, 7, 7]] [[4, 5, 6], [7, -100, -100]]
[[2, 1]] [[1, 0]]
[[3, 4, 5]] [[-100, 5, 6]]
```

The last example trains the model to predict `5` after `3, 4`, and
then `6` after `3, 4, 5`. The first prediction within the prompt
does not count. A one-token row such as `collate([[3]])` raises
`ValueError` because there is no next token. No row is truncated.

## Rules

- Provide `datasets::collation::causal_batch(rows, vocab_size, context,
  pad_id = 0, prompt_lengths = [])`. Take `[[i32]]`, three `i32` values
  and `[i32]`. Return `Result<([[i32]], [[i32]]), str>` with fresh
  input and target matrices. Check all rows before padding. Use
  one-based row and token positions in data errors.
- Require 2 to 262,144 vocabulary entries, context from 1 to 8,192,
  one to 4,096 rows and 2 through `context + 1` IDs per row. Require
  every ID including `pad_id` in `0..vocab_size`. Reject more than
  4,194,304 positions in either padded matrix. These are representation
  bounds. Choose a batch that fits the available memory.
- A nonempty `prompt_lengths` supplies one prompt length per row.
  Each length `p` is at least one and strictly smaller than the row
  length. An empty list uses `p = 1` for every row. The output width
  is the longest row length minus one. For a row of length `n`, take
  its first `n - 1` tokens as inputs and right-pad with `pad_id`.
  At zero-based column `j` the target is token `j + 1` exactly when
  `p <= j + 1 < n`. Use `-100` elsewhere. Never infer padding by
  matching an ID. An ordinary token equal to `pad_id` still counts.
- Add `make_collator(model, pad_id=0)` and
  `make_supervised_collator(model, pad_id=0)` to `byte_lm`. Read
  vocabulary and context from the model once and validate the pad
  ID before returning the callable. Capture only the dimensions and
  padding choice. The first callable takes `[[i32]]`. The second
  takes `[([i32], i32)]` with each combined token list followed by
  its prompt length. Apply the typed callback checks, including
  exact built-in lists, tuples and integers. Raise `ValueError` on
  invalid data after type checking. Leave the callable reusable.
- Return two independent CPU `torch.int64` tensors in batch-first
  order. Device movement belongs to the caller. Use existing causal
  masking and the cross-entropy ignore index. Average over contributing
  targets across the batch, including when using micro batches.
  Support `num_workers=0`. No worker serialization guarantee.

## Alternatives and costs

Directly packing one stream gives better utilization for continuous
text. Right padding is simpler for independent rows and a causal mask
prevents future padding from affecting earlier predictions. Large
differences in row length can waste work. Grouping examples by length
is a caller policy. Typed lists require snapshots and a copy into
tensors. Existing tensor sources can call the training functions
directly.

## Compatibility

The portable function works on Wasm, native Linux and Python bytecode.
The data loader needs a Python host and PyTorch. Existing fixed-window
sampling, checkpoint formats, command line settings and loss layouts
remain unchanged.

## Verification

Exercise the guide and compare padded batches, loss, gradients and
optimizer updates against an independent PyTorch model scoring each
row without padding. Check both loss layouts, partial batches, prompt
lengths, ignored tokens, invalid inputs, recovery and the lifetime of
captured data. Check both Python hosts, a fresh wheel installation and
the portable package on all targets.

## Open questions

Bucketed sampling, packing multiple examples per attention mask and
multiprocess loading can be explored separately.

## Decision and evidence

Implemented the [portable row preparation](../packages/datasets/src/collation.goo)
and [PyTorch collators](../workloads/byte_lm/src/loader.goo). Python
pad IDs are validated as `int` before conversion so a large value
cannot wrap to a valid ID. Prompt positions and right padding use
`-100` independently of the actual token values.

The [portable checks](../packages/datasets/src/checks.goo) passed on
native Linux, CPython and Wasm with Bun and Node. The [training checks](../tests/collation.py)
ran the guide, verified model collection, recovered after malformed
rows, and compared loss, gradients, AdamW state and parameters against
individual unpadded PyTorch passes. Both Python hosts covered both
model variants, loss layouts, partial batches and unequal micro batches.
[Installed clients](../tests/wheel_install.py) also trained from the
loader. The caller still owns the dataset and its restart position.
