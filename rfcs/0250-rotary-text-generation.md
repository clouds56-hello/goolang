# RFC 0250 · Continue a text prompt with a local tokenizer

**Status** Implemented
**Opened** 2026-12-20
**Related work** [packed training](0228-rotary-token-ids.md), [tokenizing text](0249-local-tokenizer-inputs.md), [adapter runs](0245-rotary-adapter-training.md), [Tokenizers Python API](https://huggingface.co/docs/tokenizers/python/latest/api/reference.html#tokenizers.Tokenizer.decode)

## Problem

The same integer can mean different words in two tokenizers with
exactly the same vocabulary size. A project needs a way to check
which tokenizer goes with a trained decoder. It should also be able
to go from a UTF-8 prompt to a UTF-8 continuation without writing
its own packing, sampling or decoding loop.

## Guide

Use the [small local tokenizer and training IDs](0249-local-tokenizer-inputs.md#guide).
Select Python with PyTorch and Tokenizers installed. This example
records the tokenizer during training and uses it on the other host.

```sh
root=target/local_tokens
export GOO_TOKENIZER="$root/tokenizer.json"
export GOO_SAMPLER=stream GOO_CORPUS_FORMAT=u16le GOO_EVAL_FORMAT=u16le
export GOO_SAVE_STATE="$root/text.pt" GOO_EPOCHS=1
printf 'blue red red' > "$root/valid.txt"
goo run workloads/rotary_train -t python -- encode_text u16le "$GOO_TOKENIZER" "$root/valid.txt" "$root/valid.ids"
goo run workloads/rotary_train -t python -- "$root/train.ids" "$root/valid.ids"
printf 'red blue' > "$root/prompt.txt"
GOO_NEW_TOKENS=0 goo run workloads/rotary_train -t native -- generate_text "$GOO_SAVE_STATE" "$root/prompt.txt" "$root/reply.txt"
cat "$root/reply.txt"
```

Expect `red blue`. Set `GOO_NEW_TOKENS=8` for up to eight new
tokens. Swapping the IDs for `red` and `blue` in the local file now
fails before publication. Restore the original file to continue.

## Rules

- Training with `GOO_TOKENIZER` takes a local tokenizer file and
  packed IDs for both splits. A fresh model defaults to one plus
  the largest assigned ID. A larger vocabulary is allowed for
  padded tables. Keep explicit and imported model dimensions and
  reject a tokenizer that exceeds them. Check every input ID,
  including IDs in validation shards, against the actual assignments.
  Do the check during the existing file scan.
- Save `settings.tokenizer_sha256` as the lowercase digest of the
  exact tokenizer bytes in complete and partial checkpoints, dense
  or adapter. No path or tokenizer data is embedded. A restart must
  preserve the presence and value of the digest. Moving an identical
  file is fine. Even a JSON formatting change needs a new run.
  This binds the user's choice of tokenizer to the run. It cannot
  prove how an externally packed file was made.
- `generate_text MODEL PROMPT OUTPUT` requires a packed checkpoint
  and `GOO_TOKENIZER`. Check any recorded digest, including its
  type. For an older or unbound packed checkpoint print a notice
  that no digest is available and validate the vocabulary and IDs.
  Leave training without this option, `generate` and `generate_ids`
  available without installing Tokenizers.
- Read one strict UTF-8 document, preserving embedded and trailing
  newlines. Apply the same encoding rules as `encode_text`. Count
  special tokens in the prompt length. Require between one and
  `max_length` IDs. Use the existing model restoration, adapter
  requirements, deterministic scope, cache, stop ID, temperature,
  top-k, seed and sliding context. Tokenization happens on CPU.
- Require every output ID to belong to the tokenizer, including
  generated IDs for padded or sparse tables. Decode the full ID
  sequence in one call. Default to `skip_special_tokens=True`.
  `GOO_SKIP_SPECIAL_TOKENS=0` keeps them.
  `GOO_ADD_SPECIAL_TOKENS=0` disables insertion on the prompt.
  These are inference choices. No chat template or automatic stop
  ID is implied. Publish UTF-8 without adding a newline. Even a
  zero-token continuation can normalize or otherwise change the
  input text.
- Keep the supplied tokenizer separate from checkpoints, data
  files, prompts and outputs, including hard and symbolic links.
  Reject bad configuration, input, codec failures and unassigned
  IDs without replacing the previous destination. Support CPython
  bytecode and native hosts. Portable packages and Wasm are unchanged.

## Alternatives and costs

Storing the tokenizer itself would simplify sharing a complete model,
but can dominate small adapter checkpoints. A digest is compact and
still lets users choose where they keep the original. A second path
for text sampling risks changing RNG or stop behavior, so only input
and output conversion should differ from packed generation.

## Compatibility

Opt in when starting a new packed run. Older checkpoints retain their
existing settings. Byte checkpoints continue to use `generate`.
Keep using the ID commands for exact token boundaries, externally
formatted chats and non-text output.

## Verification

Exercise the guide. Compare independent Python prompt IDs, sampled
IDs and decoded bytes on both hosts, CPU and available CUDA. Cover
both checkpoint stages, LoRA, restarts with moved and changed
tokenizers, raw and packed models, mismatched vocabulary assignments,
errors, aliases, sparse and padded tables and failure before replacement.

## Open questions

Supervised prompt and answer data needs an explicit loss boundary.
This proposal supplies encoding and decoding only.

## Decision and evidence

Implemented [tokenizer selection](../workloads/rotary_train/src/tokenizer.goo),
[assignment checks](../workloads/rotary_train/src/vocabulary.goo)
and [text generation](../workloads/rotary_train/src/completion.goo).
An optional digest binds the tokenizer without storing its data
in an adapter. Dense vocabularies use a range check during the
existing scan. Sparse ones also check actual assignments. Text
and ID generation share the sampling code.

The [offline comparison](../tests/rotary_text.py) reproduced
independent Python prompt IDs, sampled IDs and decoded bytes with
Tokenizers 0.23.3 on CPU and CUDA. It covered both CPython hosts,
partial and complete dense and LoRA checkpoints, a relocated
tokenizer, assignments swapped without changing vocabulary size,
unknown IDs, lost identity, normalization, stopping, special tokens,
short writes and interrupted replacement. The guide, prior local
directory workflow and all five rotary release suites passed.
Unbound packed checkpoints still depend on the caller to select
the right tokenizer.
