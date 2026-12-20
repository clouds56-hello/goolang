# RFC 0200 · Tokenize prompt and completion records for training

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Byte-pair encoding](0188-byte-pair-encoding.md), [saved vocabularies](0192-checkpoint-vocabulary.md), [causal batches](0197-causal-batches.md), [string dictionaries](0199-python-dictionaries.md)

## Problem

A supervised dataset often stores a prompt and its answer as two
strings. A loader needs to encode both and mask predictions within
the prompt. A byte-pair token can cover the final bytes of one field
and the first bytes of the next. Tokenizing the concatenation would
make the first supervised prediction ambiguous and could change the
prompt relative to inference.

## Guide

Given an installed `byte_lm` module and PyTorch, pass the existing
records straight to a data loader. The default model uses UTF-8 bytes.

```python
from torch.utils.data import DataLoader
import byte_lm as lm

model = lm.create_model()
rows = [
  {"prompt": "1+1=", "completion": "2"},
  {"prompt": "Q", "completion": "Hi"},
]
loader = DataLoader(rows, batch_size=2, collate_fn=lm.make_text_collator(model))
inputs, targets = next(iter(loader))
print(inputs.tolist())
print(targets.tolist())
```

```text
[[49, 43, 49, 61], [81, 72, 0, 0]]
[[-100, -100, -100, 50], [72, 105, -100, -100]]
```

The final `=` in the first prompt predicts `2`. A row such as
`{"prompt": "1+1=", "completion": ""}` is invalid. Provide a
nonempty answer and include any desired newline in the answer.

## Rules

- Add portable `bpe::lib::encode_batch(parts: [bytes], vocab: bytes)`
  returning `Result<[[int]], str>`. Validate the vocabulary even for
  empty input. Encode each part exactly as an independent call to
  `encode`, preserving order, repetitions and empty parts. Accept
  at most 8,192 parts with at most 2 MiB of bytes in total. No
  merge can cross the boundary between parts. Expose the operation
  through `goo_bpe` on both Python hosts.
- Add `make_text_collator(model, pad_id=0, prompt_field="prompt",
  completion_field="completion", vocab=b"")` to `byte_lm`. Require
  distinct nonempty field names and an in-range pad ID. Capture the
  dimensions, field names, pad ID and vocabulary independently from
  the model so that the loader can outlive it.
- Use the saved byte-pair vocabulary by default. An explicit nonempty
  vocabulary must be valid, match the model's vocabulary size and
  agree byte for byte with any saved vocabulary. With neither, require
  256 entries and interpret IDs as raw UTF-8 bytes. External
  tokenizers can pass their own IDs to `make_supervised_collator`.
- Accept a nonempty list of `dict<str, str>` records. Follow the
  [typed callback checks](0196-python-batch-callbacks.md). Validate
  the types of additional entries and otherwise ignore them. Both
  selected fields must exist and contain nonempty strings. Preserve
  whitespace, Unicode spelling and embedded zero bytes. Insert no
  special tokens or separators. Enforce the same total of 2 MiB
  across selected UTF-8 fields for both encodings.
- Tokenize each prompt separately from its completion. Combine their
  IDs within a row and pass the prompt token count to the
  [causal batch rules](0197-causal-batches.md). Preserve row order.
  Keep the first answer prediction, mask all earlier predictions and
  right padding, and never truncate a long record. Apply the existing
  row, context and padded matrix limits. Return two CPU `torch.int64`
  tensors with inputs and targets.
- Report invalid configuration, field contents, size or vocabulary
  as `ValueError` at the Python boundary. Identify the row for a bad
  example. A failed batch leaves the callable usable. Support
  `num_workers=0`. Callers manage dataset order, device transfer,
  training state and any stop token policy.

## Alternatives and costs

Tokenizing each field in a Python loop works but repeats the language
boundary and vocabulary processing. A batched encoder can use an
internal delimiter outside the token alphabet, then split after one
pass over the rules. Copies still cost memory. For repeated training
on a fixed corpus consider precomputing token IDs.

## Compatibility

The batch encoder runs on native Linux, Wasm and Python bytecode.
The trainer requires a Python host and PyTorch. This adds functions
without changing vocabulary formats, existing streaming behavior,
generation, weight files or the default training command.

## Verification

Compare independent tokenizations and batched results for all bytes,
multibyte text, empty parts and a rule that would merge across a
boundary. Check the portable targets, both Python hosts, installed
modules, model lifetime, custom fields, invalid data and vocabulary
mismatches. Train a small model on actual records and check its
completion loss and generated answers.

## Open questions

Streaming extremely long examples, automatic templates, padding on
the left and sampling policies need separate designs.

## Decision and evidence

Implemented [batched byte-pair encoding](../packages/bpe/src/lib.goo)
and the [text collator](../workloads/byte_lm/src/loader.goo). The
[tokenizer tests](../tests/bpe.py) compare independent pieces including
arbitrary bytes and empty fields. [Data loader checks](../tests/collation.py)
exercise Unicode, masking, field and limit failures, recovery and
callback lifetime on bytecode and native Python. A detached checkpoint
kept its original tokenizer in [the reload test](../tests/saved_vocabulary.py).

The [training example](../workloads/learn_records/src/main.goo) matched
all four answers byte for byte after 128 AdamW updates on both CPU
hosts. Completion loss fell from 5.710779 to 0.015113. This demonstrates
memorization on a fixed batch. Installed clients also exercised both
the tokenizer and collator.
