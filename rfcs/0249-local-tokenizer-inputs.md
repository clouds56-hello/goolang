# RFC 0249 · Prepare training IDs with a local tokenizer

**Status** Implemented
**Opened** 2026-12-20
**Related work** [packed IDs](0228-rotary-token-ids.md), [checked operations](0248-python-attempt.md), [Tokenizers Python API](https://huggingface.co/docs/tokenizers/python/latest/api/reference.html#tokenizers.Tokenizer)

## Problem

A Python project may already have a tokenizer with normalization,
added tokens and a post-processor. Using those exact IDs matters for
a pretrained embedding table. Today a project has to write its own
packing script before it can run the rotary trainer.

## Guide

With PyTorch and the optional `tokenizers` package installed, try a
small local fixture. A project with a saved `tokenizer.json` can
skip the Python sample.

```sh
mkdir -p target/local_tokens
python3 - <<'PY'
from tokenizers import Tokenizer, models, pre_tokenizers

codec = Tokenizer(models.WordLevel({"[UNK]": 0, "red": 1, "blue": 2}, unk_token="[UNK]"))
codec.pre_tokenizer = pre_tokenizers.Whitespace()
codec.save("target/local_tokens/tokenizer.json")
PY
printf 'red blue\nblue red\n' > target/local_tokens/train.txt
goo run workloads/rotary_train -t python -- encode_lines u16le target/local_tokens/tokenizer.json target/local_tokens/train.txt target/local_tokens/train.ids
od -An -t u1 target/local_tokens/train.ids
```

Expect four IDs with vocabulary size three. The bytes are
`1 0 2 0 2 0 1 0`. Use `GOO_CORPUS_FORMAT=u16le`,
`GOO_VOCAB_SIZE=3` and a streaming sampler to train. A single input
such as a prompt can use `encode_text` to keep its newlines.

An input that would require ID 65536 cannot use `u16le` even when
that token happens to be absent from this document. Use `u32le`.

## Rules

- Add `encode_text FORMAT TOKENIZER INPUT OUTPUT` and
  `encode_lines FORMAT TOKENIZER INPUT OUTPUT` to `rotary_train`.
  `FORMAT` is `u16le` or `u32le`. The two inputs must be distinct
  local files. Protect them through links as well. Publish a private
  output file by replacement only after the whole conversion succeeds.
  Missing support, invalid input or a failed write leaves an existing
  destination intact.
- Load the local JSON bytes with `tokenizers.Tokenizer.from_buffer`.
  Hash those same bytes with SHA-256 for reporting. No model name,
  network access, custom Python code or auxiliary Transformers
  configuration is involved. Use the vocabulary including added
  tokens. Report the minimum table size as one plus its greatest ID.
  Require a size from 2 through 262144 and a format wide enough to
  hold it. Reject output IDs absent from the vocabulary.
- Disable saved padding and truncation. Preserve normalization,
  pre-tokenization, added tokens and the post-processor. Follow
  `encode` with `add_special_tokens=True` by default. Set
  `GOO_ADD_SPECIAL_TOKENS=0` to disable that option. Reject active
  BPE dropout so an accidental stochastic encoding cannot change a
  corpus between runs.
- Read strict UTF-8. A document is one record including every
  newline. The line command splits at LF, drops that LF and an
  immediately preceding CR, and retains an unterminated last record.
  Keep empty records between terminators. A final LF creates no
  extra record. Stream bounded groups of records, allowing for the
  largest individual line. Apply the tokenizer separately to each
  record and concatenate the results without inserting other IDs.
  This is one continuous language modeling stream.
- Reject a total of zero IDs. A one-token file can be a prompt.
  Training still requires at least two tokens per file. Print counts,
  storage format, minimum vocabulary size and tokenizer digest.
  Keep the existing packed file layout without a header or sidecar.
  Share `tensors::packed::encode_values(values, width)` with the
  tensor writer. It accepts a Python iterable of unsigned integers
  representable in the selected 1, 2 or 4 bytes and returns the
  corresponding Python bytes without constructing a tensor.
- Provide the commands on both CPython hosts. Load the optional
  library only for operations that use it. Portable packages,
  existing BPE tools and the Wasm target are unaffected.

## Alternatives and costs

Retaining prepacked input lets a project inspect and reuse exactly
the same token stream for many training jobs. Encoding on every
restart would repeat the work. Delegating to the original tokenizer
costs a Python dependency and preserves its vocabulary and rules.
Whole-document encoding may need substantial memory. The streaming
variant changes record boundaries and can apply special tokens many
times, so the caller chooses it explicitly.

## Compatibility

Existing packed datasets and checkpoints need no change. A raw ID
file carries no proof of its origin. The caller must keep the matching
tokenizer, corpus settings and model vocabulary together.

## Verification

Compare emitted bytes with independently encoded and packed Python
data. Cover saved truncation and padding, UTF-8, normalization, added
and special tokens, chunk boundaries, empty inputs, malformed JSON,
wide IDs, aliases, late failures and missing optional support. Compare
training updates, restarts and generation on both hosts, CPU and
available CUDA. Run the guide offline.

## Open questions

Checking the tokenizer used for text generation against a checkpoint
is a follow-up. Prompt templates and loss masking need their own rules.

## Decision and evidence

Implemented in the [tokenizer commands](../workloads/rotary_train/src/tokenizer.goo)
and [packed writer](../packages/tensors/src/packed.goo). Keeping
the document and line modes separate makes record boundaries and
special-token insertion explicit. The writer uses a temporary file
and checks the result before replacement.

[Offline comparisons](../tests/rotary_tokenizer.py) with Tokenizers
0.23.3 matched the Python IDs byte for byte on both hosts, including
added tokens, a sparse vocabulary through ID 262143, blank records
and an oversized line. Late invalid UTF-8 and a failed rename kept
the original output. Six PyTorch updates, cross-host restarts and
twelve sampled IDs agreed on CPU and CUDA. Both tensor package runs,
five rotary release suites and three byte-model suites passed.

In a synthetic line check the same three-entry tokenizer produced
237,568 and 3,801,088 IDs from 8,192 and 131,072 equal-length rows.
Sampled process peak resident memory on Linux was about 531 MiB
in all four runs including PyTorch. This comparison covers one
tokenizer and record shape. A single long document can require
substantially more space.
