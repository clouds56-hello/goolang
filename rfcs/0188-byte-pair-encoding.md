# RFC 0188 · Portable byte-pair encoding

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Packed tokens](0174-packed-token-ids.md), [generation](0186-token-generation.md), [Python errors](0187-python-result-errors.md)

## Problem

A project can already train on integer IDs prepared in Python. To move
the tokenizer too, the same merge rules must travel from training to
validation and generation. Rebuilding the rules on a new file changes
the meaning of IDs and leaks information from the validation set.
Splitting Unicode characters before learning also makes it hard to
represent arbitrary binary input and incomplete predictions.

## Guide

Use a local `bpe` dependency on `packages/bpe`. This example fits
two merges on one small training input.

```rust
use bpe::lib::{train, vocab_size, encode, decode};

fn main() {
  let Result::Ok(vocab) = train(b"ababab", 258) else { assert(false); return; };
  assert(vocab_size(vocab) == Result::Ok(258));
  assert(encode(b"ababab", vocab) == Result::Ok([257n, 256n]));
  assert(encode(b"aba", vocab) == Result::Ok([256n, 97n]));
  assert(decode([256n, 97n], vocab) == Result::Ok(b"aba"));
  assert(decode([258n], vocab).is_err());
}
```

Build a local wheel with `goo wheel packages/bpe --out-dir target/wheels`
or add `-t extension` on a supported Linux host. Install the wheel
in a compatible Python environment and run the same operations.

```python
import goo_bpe

vocab = goo_bpe.train(b"ababab", limit=258)
assert goo_bpe.vocab_size(vocab) == 258
assert goo_bpe.encode(b"ababab", vocab) == [257, 256]
assert goo_bpe.decode([256, 97], vocab) == b"aba"
try:
  goo_bpe.decode([258], vocab)
except ValueError as error:
  assert "258" in str(error)
else:
  raise AssertionError("unknown ID")
```

Use `goo run workloads/prepare_tokens -t wasm -- fit train.txt 320 merges.bpe`
and `goo run workloads/prepare_tokens -t wasm -- encode merges.bpe train.txt train.bin`.
Encode a separate validation file with the same `merges.bpe`. Pass
the reported vocabulary size to the trainer and use `u16le` for both
files. Keep the vocabulary with the resulting weights.

## Rules

- Implement a portable library in Goo. Each operation returns
  `Result<T, str>`. Python callers receive `T` or a
  [`ValueError`](0187-python-result-errors.md). Pass the vocabulary as `bytes`. Keep model
  input IDs as `[int]`, including across a Python call. No Python,
  PyTorch or foreign code dependency for preprocessing.
- `train(data: bytes, limit: int = 512n)` returns the vocabulary.
  Choose a target from 256 through 65,536, including the 256 base
  byte IDs. Count every adjacent pair, including overlaps. Choose
  the most frequent pair, breaking ties by smaller left ID, then
  smaller right ID. Stop at the target or when no pair occurs twice.
  Empty and one-byte inputs produce the base vocabulary.
- Assign each chosen pair the next sequential ID starting at 256.
  Replace all non-overlapping matches from left to right in one
  pass before counting again. For `aaa`, `aa` has two occurrences
  and produces `[256, 97]`. An input is one byte sequence. No text
  normalization, implicit document separator, padding, special ID
  or pre-tokenization.
- The vocabulary starts with the five bytes `b"GBPE\x01"`. Each
  subsequent four-byte record holds the left and right IDs, each
  an unsigned little-endian 16-bit integer. Record zero defines
  ID 256. The file length implies the merge count. Reject unknown
  versions, incomplete records, more than 65,280 records, repeated
  pairs and any reference to the current or a later ID. The file
  records the rules, with no training examples or frequency counts.
  A learned token can still reveal part of the training data.
- `vocab_size(vocab: bytes)` checks the vocabulary and returns the
  actual number of IDs as `i32`. `encode(data: bytes, vocab: bytes)`
  applies the recorded replacements in order and returns `[int]`.
  `decode(ids: [int], vocab: bytes)` expands each ID back to its
  original bytes and concatenates the pieces. Reject negative or
  unknown IDs without truncation. An arbitrary valid ID sequence
  can have the same bytes as a shorter sequence. Every input byte
  sequence must round-trip through encode and decode.
- Check the file even for empty input. Limit one input and its
  decoded size to 2 MiB, including a limit of 2,097,152 supplied IDs.
  Catch excessive expansion before building an unbounded result.
  Host memory limits also apply. Encoding pieces independently
  creates boundaries where merges cannot cross.
- The sample command takes `fit INPUT LIMIT OUTPUT` or
  `encode VOCAB INPUT OUTPUT`. Use fresh output paths. Check inputs
  and reject existing destinations before writing. Encoding uses
  the [portable packer](../packages/datasets/src/tokens.goo).
  An empty encoding is legal, though training needs enough IDs for
  at least one window.

## Alternatives and costs

An existing tokenizer is the right choice for a pretrained model
with a specific normalization, splitting or special-token scheme.
This format serves new small models. Learning on a sample and
reusing the vocabulary across files bounds fitting work. Repeated
passes cost time as the vocabulary grows. More classes can also
increase projection and loss memory. Report both bytes and token
counts, and compare models using a consistent unit.

## Compatibility

No changes to the trainer's packed format or checkpoint layout.
Run the same library on CPython, Wasm and native Linux. Install
the bytecode or extension wheel as `goo_bpe`. The file format is
specific to this package.

## Verification

Exercise the guide, ties, self-overlap, arbitrary bytes and Unicode,
unseen validation text, version and length errors, duplicate pairs,
cycles, large IDs and expansion limits. Compare independent fitting
and encoding against all hosts. Install the wheels without sources,
train from the packed files, score a separate file and decode a
generated continuation. Report costs and limitations.

## Open questions

Large-corpus fitting, normalization, compatibility with third-party
models and tokenizer metadata inside checkpoints are future work.

## Decision and evidence

Implemented the [portable library](../packages/bpe/src/lib.goo),
[preparation command](../workloads/prepare_tokens/src/main.goo) and
[Python wheels](../tests/wheel_install.py). The [independent tests](../tests/bpe.py)
exercise ties, unseen input, all bytes, malformed rules, negative
and large IDs, a 65,280-rule chain and bounded expansion. The
[command checks](../tests/cli/bpe.rs) use CPython, Wasm on Node and
Bun and native Linux. CPython 3.12 through 3.14 passed both Python
targets, including the nested integer checks from [RFC 0189](0189-python-sequence-inputs.md).

The [guide](../packages/bpe/README.md#fit-train-and-generate) trains
on one split, validates on another and generates using an installed
tokenizer and trainer. Larger vocabularies reduced held-out token
count on the small example. Packed 16-bit output still occupied
more bytes than the original file. The [measurements](../packages/bpe/README.md#compare-vocabularies)
include the fitting cost, model changes and limits of this comparison.
