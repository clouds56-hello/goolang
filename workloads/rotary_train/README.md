# Run a rotary language model experiment in Goo

Give the [training command](src/main.goo) two files. It learns to
predict the next byte or token of the first and reports performance on
the second. Goo builds the batches, creates a [decoder](../rotary_lm/README.md)
and AdamW, runs the [epoch loop](../causal_epoch/README.md) and
saves restart points. Both hosts use CPython with PyTorch. You can
run this example without writing a Python driver or installing a wheel.

## Try a restart

From the repository root on Linux, run two epochs in bytecode and
the remaining two in a native executable. The native build also
needs Clang and the matching Python development headers. Set
`GOO_PYTHON` to the interpreter with PyTorch if needed. The file
revisions below keep the input bytes fixed as the docs change.

```sh
cargo build --release --locked
mkdir -p target/rotary
git show f97736c:docs/targets.md > target/rotary/train.md
git show f97736c:docs/macros.md > target/rotary/held_out.md
export CUDA_VISIBLE_DEVICES=""
export GOO_SAVE_STATE=target/rotary/model.pt
GOO_EPOCHS=2 target/release/goo run workloads/rotary_train -t python -- target/rotary/train.md target/rotary/held_out.md
GOO_EPOCHS=4 GOO_RESUME="$GOO_SAVE_STATE" target/release/goo run workloads/rotary_train -t native -- target/rotary/train.md target/rotary/held_out.md
```

Expect five evaluations in total. On one CPU thread with CPython
3.14.10 and PyTorch 2.15.0, seed 42 gave the following output.

```text
epoch 0  loss 5.758929  correct 19/4868
epoch 1  loss 3.216781  correct 846/4868
epoch 2  loss 3.048804  correct 1017/4868
resuming after epoch 2
epoch 3  loss 2.978165  correct 1128/4868
epoch 4  loss 2.878458  correct 1264/4868
```

Loss is mean cross-entropy in nats per target byte. `correct` counts
the targets that had the highest predicted score. Both documents
are short. This exercise checks a training pipeline and restart
behavior. It gives little information about language quality on a
larger corpus.

The [experiment](src/experiment.goo) reads `report["tokens"]` and
`report["correct"]` as integers and `report["loss"]` as a float.
The [epoch package](../causal_epoch/README.md#read-epoch-reports-in-goo)
declares the keys once. The command checks the target count before
printing and saves the same Python dictionary in the checkpoint.

## Stream a collection of files

For two long byte files, set `GOO_SAMPLER=stream`. The loader
reads one batch at a time in file order. For a local shuffle, set
`GOO_SAMPLER=shuffle` and optionally `GOO_SHUFFLE_BATCHES`. Each
group contains up to that many batches. Validation stays in order.

You can also use [ordered shard manifests](../../packages/datasets/README.md)
for either input. Here a Wasm program checks the training manifest.
The native host continues from a checkpoint produced by bytecode.
Run in a fresh shell after building Goo as above.

```sh
mkdir -p target/stream
git show f97736c:docs/targets.md > target/stream/targets.md
git show f97736c:docs/primitives.md > target/stream/primitives.md
git show f97736c:docs/macros.md > target/stream/held_out.md
printf '[{"path":"targets.md"},{"path":"primitives.md"}]\n' > target/stream/train.json
target/release/goo run workloads/shard_plan -t wasm -- target/stream/train.json
export CUDA_VISIBLE_DEVICES=""
export GOO_CORPUS_FORMAT=shards GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=4
export GOO_SAVE_STATE=target/stream/model.pt
GOO_EPOCHS=1 target/release/goo run workloads/rotary_train -t python -- target/stream/train.json target/stream/held_out.md
GOO_EPOCHS=2 GOO_RESUME="$GOO_SAVE_STATE" target/release/goo run workloads/rotary_train -t native -- target/stream/train.json target/stream/held_out.md
```

`GOO_CORPUS_FORMAT=shards` and `GOO_EVAL_FORMAT=shards` select
manifests independently. Both default to `text`, one raw file.
A manifest requires a streaming sampler. For byte training use `text`, the default.
For other tokenizers use [packed IDs](#train-on-packed-token-ids). Relative paths start beside the manifest.
Keep these files immutable during training and separate the two
splits, manifests and checkpoint paths. Repeating a training entry
weights that file more heavily. Files can move before a restart
if the order, repetitions, file boundaries and contents stay the same.

Each file starts a new sequence. A batch can contain rows from
both sides of a file boundary. The model never uses the last byte
of one file to predict the first byte of the next. The example
has 1,104 rows in 138 batches with 70,579 targets and 46 updates
per epoch. On the CPU setup above, the restart matched every
field of both uninterrupted hosts after 92 updates.

| Seed | Initial validation loss | Two epochs in order | Two epochs with four-batch shuffle |
| ---: | ---: | ---: | ---: |
| 42 | 5.758929 | 2.801387 | 2.795025 |
| 73 | 5.733119 | 2.818767 | 2.814639 |
| 107 | 5.775988 | 2.814362 | 2.808778 |

These small differences depend on the input order. On seed 42,
the shuffled model had a lower loss but got five fewer targets
right, 1,246 versus 1,251. Shuffle groups preserve topic order
on scales larger than a group. Mix the source documents with
that in mind.

### Check the memory bound

The [window loader](src/windows.goo) uses one lazy range and
stores a cumulative row count per file. The counts stay in a
[Python sequence](../../docs/python.md#read-a-live-python-sequence).
The loader passes that same list to `bisect_right` and reads only the
offsets it needs. The collator reads the starting index and size of
each sequential batch. A [test](../../tests/rotary_streaming.py)
uses a batch that raises if the collator tries to iterate over it.

The [startup scan](src/files.goo)
reads each file in chunks of up to 1 MiB to verify its digest,
including when resuming. For `B` rows per batch and `G` batches
per group, the largest byte matrix has `B × G × (GOO_CONTEXT + 1)`
bytes. Allow room for a contiguous read of up to
`B × G × GOO_CONTEXT + 1` bytes, lengths and the local permutation,
and for the current batch as int64 IDs and a Boolean mask. Only
the current batch moves to the training device. Choose the batch
size, context and group size together to fit available memory.

The [Linux measurement](../../tests/rotary_memory.py) creates a
temporary sparse file, scans it and stops after two real optimizer
steps. Set the size in MiB. Use a filesystem supporting sparse
files. Each invocation measures peak process memory including
CPython, PyTorch, the model and optimizer.

```sh
target/release/goo build workloads/rotary_train -t python -o target/rotary_train.pyc
CUDA_VISIBLE_DEVICES="" python3 -I tests/rotary_memory.py target/rotary_train.pyc 256
```

| Logical input | Digest reads | Peak RSS in KiB |
| ---: | ---: | ---: |
| 4 MiB | 4 | 650,168 |
| 256 MiB | 256 | 649,924 |
| 34 GiB | 34,816 | 648,492 |

The host had 31 GiB of RAM. For each input, the first six training
batches needed two 2,049-byte window reads and two permutations
of 32 rows. The digest pass still grows with total input size.
The sparse-file check covers startup and the first two updates.
Use the smaller documents above for full training and validation.

## Train on packed token IDs

Use the tokenizer from your Python project with `stream` or
`shuffle`. Supply unsigned little-endian IDs in a file without
a header. Select the training and evaluation widths separately.
A file needs at least two whole IDs. Every ID must be smaller
than `GOO_VOCAB_SIZE`, even if it occurs only in the validation set.
Use the same tokenizer and ID assignments for every file and prompt.

| Format | Bytes per ID | Python encoding | Largest stored ID |
| --- | ---: | --- | ---: |
| `u16le` | 2 | `struct.pack("<H", token)` | 65,535 |
| `u32le` | 4 | `struct.pack("<I", token)` | 4,294,967,295 |

The model supports at most 262,144 entries. The [reader](src/files.goo)
checks alignment and the range of all unsigned IDs on CPU during
the digest scan. Both widths can appear in one manifest. Include
`"format": "u16le"` or `"format": "u32le"` on **each** entry.
Keep both splits entirely in packed IDs. Mixing with raw byte
files fails. The checkpoint records the vocabulary size, a
`token_format` of `packed` and the ordered fingerprints including
each file's width. Keep the original tokenizer separately.

Lengths, targets and limits now count tokens. Use four bytes per
entry for the int32 shuffle matrix and the file's own width per
entry for the contiguous input read. Each batch moves to the
model as int64 IDs. A large vocabulary also increases the sizes
of the embedding, output projection, optimizer and logits.

### Use a local tokenizer.json

With PyTorch and the optional [Tokenizers package](https://huggingface.co/docs/tokenizers/python/latest/api/reference.html#tokenizers.Tokenizer)
in `GOO_PYTHON`, load a local file directly. The
[small fixture](../../rfcs/0249-local-tokenizer-inputs.md#guide)
provides a three-token vocabulary and training input for this
example. A real project can supply its own files and use the
vocabulary size reported by the command.

```sh
export GOO_PYTHON="$(command -v python3)"
root=target/local_tokens
printf 'blue blue red\n' > "$root/valid.txt"
target/release/goo build workloads/rotary_train -t python -o "$root/rotary_train.pyc"
"$GOO_PYTHON" -I "$root/rotary_train.pyc" encode_lines u16le "$root/tokenizer.json" "$root/train.txt" "$root/train.ids"
"$GOO_PYTHON" -I "$root/rotary_train.pyc" encode_text u16le "$root/tokenizer.json" "$root/valid.txt" "$root/valid.ids"
export GOO_SAMPLER=stream GOO_CORPUS_FORMAT=u16le GOO_EVAL_FORMAT=u16le
export GOO_VOCAB_SIZE=3 GOO_SAVE_STATE="$root/model.pt"
"$GOO_PYTHON" -I "$root/rotary_train.pyc" "$root/train.ids" "$root/valid.ids"
```

Use `encode_text` for one strict UTF-8 document, including its
newlines. Use `encode_lines` to tokenize one record per LF or CRLF.
It preserves blank records and a final line without a newline.
It works in groups and needs space for the longest line. Encoded
records form a single continuous stream. To keep two files' training
windows separate, put their outputs in a shard manifest.

Both commands use the saved tokenizer, including normalization and
added tokens. They disable padding and truncation, and reject active
BPE dropout. The post-processor may add special tokens once per
record. Set `GOO_ADD_SPECIAL_TOKENS=0` to pass
`add_special_tokens=False`. Check the resulting IDs against your
project's prompt formatting. Only the tokenizer file is read.
Transformers chat templates and other project settings stay external.

Each command reports the number of records and IDs, the minimum
embedding table size and the SHA-256 digest of the tokenizer bytes.
Choose `u32le` if the minimum size exceeds 65,536. Keep the original
tokenizer and the settings used to encode the corpus. An ID file
can contain a single token for generation. An empty result fails.
The output replaces an existing file only after conversion succeeds.

To repeat the [offline checks](../../tests/rotary_tokenizer.py),
build both hosts with the same interpreter selected above. Add
`--cuda` on a CUDA device.

```sh
target/release/goo build workloads/rotary_lm -t python -o "$root/rotary_lm.pyc"
target/release/goo build workloads/rotary_train -t native -o "$root/trainer"
"$GOO_PYTHON" -I tests/rotary_training.py "$root" --tokenizer
```

### Continue a text prompt

Set `GOO_TOKENIZER` when starting a **new** packed or paired run to check
that every training and validation ID is assigned by that local
tokenizer. The scan also checks each shard. A fresh model can
infer the vocabulary size from this file. For a padded table use
a larger `GOO_VOCAB_SIZE` or keep the imported decoder's dimensions.

Continue the [small local example](#use-a-local-tokenizerjson)
with the same interpreter and data files. Start a new checkpoint
so its settings include the tokenizer.

```sh
root=target/local_tokens
export GOO_TOKENIZER="$root/tokenizer.json" GOO_SAVE_STATE="$root/text.pt"
export GOO_SAMPLER=stream GOO_CORPUS_FORMAT=u16le GOO_EVAL_FORMAT=u16le
GOO_EPOCHS=1 "$GOO_PYTHON" -I "$root/rotary_train.pyc" "$root/train.ids" "$root/valid.ids"
printf 'red blue' > "$root/prompt.txt"
GOO_NEW_TOKENS=8 "$GOO_PYTHON" -I "$root/rotary_train.pyc" generate_text "$root/text.pt" "$root/prompt.txt" "$root/reply.txt"
cat "$root/reply.txt"
```

Complete and partial checkpoints store `settings.tokenizer_sha256`,
the digest of the exact file bytes. An identical copy works after
moving the project. A different file, even with the same vocabulary
size, fails on resume or text generation. Keep the original file.
This check records the tokenizer you specified. Raw ID files cannot
prove which tokenizer made them. An older packed checkpoint without
a digest accepts an explicit tokenizer for generation and prints a
notice about the missing identity. Resume such runs with
`GOO_TOKENIZER` unset.

`generate_text MODEL PROMPT OUTPUT` reads the full UTF-8 prompt as
one document. It needs between one and `max_length` IDs after
encoding. `GOO_ADD_SPECIAL_TOKENS=0` disables special tokens added
to the prompt. The [sampling options](#generate-from-saved-weights)
count IDs. For an adapter checkpoint supply the original
`GOO_INIT_LLAMA` too.

The command decodes the prompt and continuation together, skipping
special tokens by default. Set `GOO_SKIP_SPECIAL_TOKENS=0` to show
them. The file contains UTF-8 with no extra newline. Even with
`GOO_NEW_TOKENS=0` the tokenizer can normalize spaces or spelling.
A generated ID without a vocabulary entry fails before replacement.
Use `generate_ids` to keep the exact sequence. The raw ID commands
work without Tokenizers installed. For byte checkpoints use `generate`.

### Run a tokenizer end to end

Run the [full example in RFC 0228](../../rfcs/0228-rotary-token-ids.md#guide)
to fit a vocabulary, encode the inputs, switch hosts during training
and decode the result in Python. The following commands start
from the prepared ID files in that example.

```sh
export CUDA_VISIBLE_DEVICES=""
export GOO_CORPUS_FORMAT=u16le GOO_EVAL_FORMAT=u16le GOO_VOCAB_SIZE=320
export GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=4 GOO_EPOCHS=4
export GOO_SAVE_STATE=target/packed/model.pt
GOO_MAX_UPDATES=5 target/release/goo run workloads/rotary_train -t python -- target/packed/train.ids target/packed/valid.ids
GOO_RESUME="$GOO_SAVE_STATE" target/release/goo run workloads/rotary_train -t native -- target/packed/train.ids target/packed/valid.ids
GOO_SEED=73 GOO_TEMPERATURE=0.8 GOO_TOP_K=12 target/release/goo run workloads/rotary_train -t python -- generate_ids u16le target/packed/model.pt target/packed/prompt.ids target/packed/reply.ids
```

The 320-entry tokenizer converted 28,713 training bytes into
18,957 IDs and 4,869 validation bytes into 3,454 IDs. With seed
42 the model scored 3,453 validation targets. Mean validation
loss fell from 5.919539 to 4.060073 nats per token over four
epochs. All 52 updates led to the same final checkpoint values
as uninterrupted training.

`generate_ids FORMAT MODEL PROMPT OUTPUT` takes a packed prompt
and returns the prompt plus the new tokens in the same format.
Choose `u32le` for a model with more than 65,536 entries, even
if the prompt contains only small IDs. [Sampling options](#generate-from-saved-weights)
use token units and the model's actual vocabulary. Byte checkpoints
can use either command. Packed checkpoints require `generate_ids`.

With the [tokenizer wheel](../../packages/bpe/README.md#fit-train-and-generate)
installed, decode once at the end.

```python
from pathlib import Path
from struct import iter_unpack
import goo_bpe

root = Path("target/packed")
vocabulary = (root / "merges.bpe").read_bytes()
reply = (root / "reply.ids").read_bytes()
ids = [token for token, in iter_unpack("<H", reply)]
assert len(ids) == 8 + 32
response = goo_bpe.decode(ids, vocabulary)
assert response.startswith(b"The compiler ")
print(response.decode("utf-8", errors="replace"))
```

Both command hosts and both installed Python clients produced
the same 40 IDs, or 80 bytes on disk. They decoded to 63 bytes
beginning with `The compiler to`. This tiny training set produced
fragments. Keep the original IDs if your tokenizer can produce
the same text from different token sequences.

### Compare vocabulary sizes

A change in tokenization changes the unit of loss. The
[benchmark](../../scripts/benchmark_bpe.ts) fits on training
data only. It prepends one newline ID as validation context so
the loss includes the first held-out token. Multiply mean loss
by the number of predicted IDs and divide by the original byte
count and `ln(2)` to get bits per source byte.

```sh
bun run scripts/benchmark_bpe.ts --rotary target/packed/train.md target/packed/held_out.md
```

Each model saw four passes through its training IDs. All used
the same window, width, learning rate and four-batch shuffle
as above. The table gives means over seeds 42, 43 and 44 on one
CPU thread. The [original byte trainer comparison](../../packages/bpe/README.md#compare-vocabularies)
uses a fixed update count instead.

| Vocabulary | Training IDs | Held-out IDs | Updates | Bits per source byte |
| ---: | ---: | ---: | ---: | ---: |
| 256 | 28,713 | 4,869 | 76 | 4.317 |
| 320 | 18,957 | 3,454 | 52 | 4.163 |
| 512 | 13,302 | 2,767 | 36 | 4.005 |

The 512-entry model had the lowest value for all three seeds.
It had more parameters, longer spans of text per window and fewer
optimizer steps. The result is specific to this small split.

## Train on prompt and completion pairs

Use a UTF-8 JSON Lines file per split for supervised fine-tuning.
Each record supplies one prompt and its expected completion. The
model sees the entire prompt as context. Its last prompt position
predicts the first answer token. The loss, accuracy and gradient
normalization count only completion tokens, including any explicit
stop ID. Each record gets its own attention row. Shorter rows are
right padded and their padding is ignored.

With the [small local tokenizer](#use-a-local-tokenizerjson) and
bytecode from above, train on three answer tokens and validate on
one. Use a fresh shell with the same `GOO_PYTHON` interpreter.

```sh
root=target/local_tokens
printf '%s\n' '{"prompt":"red","completion":" blue"}' \
  '{"prompt":"blue red","completion":" red blue"}' > "$root/train.jsonl"
printf '%s\n' '{"prompt":"red red","completion":" blue"}' > "$root/valid.jsonl"
export GOO_TOKENIZER="$root/tokenizer.json" GOO_SAVE_STATE="$root/pairs.pt"
export GOO_SAMPLER=stream GOO_CORPUS_FORMAT=pairs GOO_EVAL_FORMAT=pairs
GOO_EPOCHS=1 "$GOO_PYTHON" -I "$root/rotary_train.pyc" "$root/train.jsonl" "$root/valid.jsonl"
printf 'red red' > "$root/prompt.txt"
GOO_ADD_SPECIAL_TOKENS=0 GOO_NEW_TOKENS=1 "$GOO_PYTHON" -I "$root/rotary_train.pyc" generate_text "$root/pairs.pt" "$root/prompt.txt" "$root/answer.txt"
cat "$root/answer.txt"
```

For [integer IDs alone](../../rfcs/0251-rotary-completion-training.md#guide)
omit `GOO_TOKENIZER` and set `GOO_VOCAB_SIZE`. For example, a
project can apply its own chat template and include an end marker.

```json
{"prompt":[1,5,2],"completion":[6,7,4]}
```

Both fields must be strings or both must be arrays of integers.
With a tokenizer you can mix the two kinds of records. Each field
must produce at least one assigned ID. The whole pair can have at
most `GOO_CONTEXT + 1` IDs. The loader preserves whitespace and
encodes the fields separately, so a merge cannot cross the answer
boundary. Include any separators, role markers and stop tokens
yourself. Training adds none and never truncates the record.
Use `GOO_ADD_SPECIAL_TOKENS=0` to match this prompt policy when
[generating text](#continue-a-text-prompt).

Choose `stream` or grouped `shuffle`. To adapt existing weights add
[`GOO_INIT_LLAMA`](#start-from-a-local-directory) and optionally
[`GOO_LORA_RANK`](#resume-low-rank-adapter-training). Before the
first update the loader validates both files and stores their IDs
in temporary files. Allow four bytes of temporary disk per token
and about sixteen bytes of in-memory counts per record, plus the
current input and batch buffers. The files close on exit. Each
[restart](#stop-at-an-optimizer-update) rebuilds them and checks
the original bytes, encoded IDs and prompt boundaries. Keep both
inputs, the field names and the tokenizer unchanged.

## Score held-out completions

Use `score_pairs MODEL INPUT OUTPUT` to compare answers without an
optimizer or another training step. Try the
[small training example](../../rfcs/0251-rotary-completion-training.md#guide)
first. Then supply two candidate completions for the same prompt.

```sh
printf '%s\n' '{"prompt":[5,2],"completion":[6,4]}' \
  '{"prompt":[5,2],"completion":[3,4]}' > target/pairs/choices.jsonl
GOO_LOSS_CHUNK_SIZE=3 goo run workloads/rotary_train -t python -- \
  score_pairs target/pairs/run.pt target/pairs/choices.jsonl target/pairs/scores.jsonl
cat target/pairs/scores.jsonl
```

For the example checkpoint the answers had log probabilities
of about −3.454 and −3.050 on CPU. The second answer was more
probable. Each had one correct token out of two. To rank complete
candidates by probability, take the highest `log_probability`.
Use the lowest `loss` to compare averages per token. Length can
change the ranking.

The output has one [score object](../causal_epoch/README.md#score-held-out-completions)
per input line in the same order. The command prints a JSON
summary with total rows, batches, scored tokens, correct tokens,
exact rows and mean token loss. Each token is predicted from the
supplied prefix. For free-running answers use
[generation](#generate-from-saved-weights). Include an explicit
end marker to score it.

- Use a complete or partial checkpoint trained with packed IDs or
  [pairs](#train-on-prompt-and-completion-pairs). Provide the matching
  `GOO_INIT_LLAMA` for compact adapters. The decoder's configuration
  determines the maximum input length.
- To compare with a base model, pass its [local Llama directory](#start-from-a-local-directory)
  as `MODEL`. `GOO_CONTEXT` and `GOO_COMPACT_ATTENTION` apply to
  that directory just as they do when starting a new run.
- Set `GOO_TOKENIZER` for strings or any checkpoint that records
  a tokenizer. The summary's `tokenizer_verified` is true when
  the supplied tokenizer matched a saved digest. Otherwise the
  command checks vocabulary bounds and any supplied assignments.
- `GOO_PROMPT_FIELD` and `GOO_COMPLETION_FIELD` select the input
  fields. Scoring runs in FP32 with `GOO_BATCH_SIZE` rows at a
  time (default eight). `GOO_LOSS_CHUNK_SIZE` limits each projection
  to a positive number of scored positions (default 128).
  Use `GOO_DEVICE` and `GOO_DETERMINISTIC` as for training.
- Choose a separate output file in an existing directory. The
  command checks all records, writes scores to a temporary file
  and replaces the destination only after successful scoring.

## Fine-tune local Llama weights

Start with the [supported Llama configuration](../rotary_lm/README.md#transfer-a-local-llama-model)
and a trusted local PyTorch state dictionary. In the Python project
save the two fields below. Keep its tokenizer and configuration
for inference.

```python
import torch

torch.save({"config": source.config.to_dict(), "model": source.state_dict()}, "initial.pt")
```

Prepare disjoint [packed ID files](#train-on-packed-token-ids)
with that tokenizer. This example assumes two `u16le` inputs and
a model supporting at least 65 positions. In a fresh shell, use a
new directory for outputs.

```sh
cargo build --release --locked
mkdir -p target/tune
target/release/goo build workloads/rotary_train -t native -o target/tune/trainer
export GOO_CORPUS_FORMAT=u16le GOO_EVAL_FORMAT=u16le GOO_SAMPLER=stream
export GOO_CONTEXT=64 GOO_EPOCHS=1 GOO_LEARNING_RATE=0.0001
GOO_INIT_LLAMA=initial.pt GOO_SAVE_STATE=target/tune/trained.pt target/tune/trainer train.ids valid.ids
target/tune/trainer export_llama target/tune/trained.pt target/tune/updated.pt
```

Load the result into the original Python model.

```python
updated = torch.load("target/tune/updated.pt", map_location="cpu", weights_only=True)
source.load_state_dict(updated, strict=True)
```

- For full fine-tuning, `GOO_INIT_LLAMA` starts fresh AdamW state. The [loader](src/base.goo)
  reads a local bundle on CPU and copies the supported FP32, BF16
  or FP16 weights into FP32 training parameters. Allow memory for
  the source and destination during conversion. Use only trusted
  files, including with [weights-only loading](https://docs.pytorch.org/docs/stable/generated/torch.load.html).
- The source supplies vocabulary, width, head counts, layers,
  intermediate width, embedding sharing, normalization epsilon,
  rotary base and padding index. Omit architecture overrides or
  set matching values. The usual size bounds still apply.
  `GOO_CONTEXT` defaults to 64 or the maximum input length minus
  one, whichever is smaller. Goo uses `context + 1` columns for
  training and for the generation window in saved checkpoints.
- To [interrupt a run](#stop-at-an-optimizer-update), save a
  checkpoint and set `GOO_MAX_UPDATES`. Resume with `GOO_RESUME`
  alone in place of `GOO_INIT_LLAMA`. The original bundle can be
  removed. The checkpoint supplies the architecture and window.
  Keep data and other training settings unchanged.
- `export_llama CHECKPOINT OUTPUT` accepts partial and complete
  checkpoints. It copies the FP32 weights into Python layout,
  preserving shared embeddings. Keep the Goo checkpoint to resume
  training. The exported file contains just the state dictionary.

The [complete example](../../rfcs/0241-rotary-fine-tuning.md#guide)
builds a small local model, stops after one update, resumes and
loads the exported weights in Python. Run its optional
[Transformers comparison](../../tests/llama_fine_tuning.py)
in an environment with PyTorch and Transformers.

```sh
HF_HUB_OFFLINE=1 python3 -I tests/llama_fine_tuning.py target/tune/trainer
```

With PyTorch 2.15.0 and Transformers 5.27.1, the largest absolute
weight difference across all 21 tensors after four CPU updates
was 6.29 × 10⁻⁸. The [restart checks](../../tests/rotary_initial.py)
also transferred tied and untied models, switched hosts at update
two of six and reproduced uninterrupted CPU and CUDA checkpoints
on the same device.

## Start from a local directory

Use a supported [Llama directory](../rotary_lm/README.md#load-a-local-llama-directory)
in place of the initial PyTorch file for either full or adapter
training. Install `safetensors` in the interpreter used by the
command. The following assumes the [packed IDs](#train-on-packed-token-ids)
and executable prepared above.

```sh
export GOO_INIT_LLAMA=./my_model
export GOO_CORPUS_FORMAT=u16le GOO_EVAL_FORMAT=u16le GOO_SAMPLER=shuffle
export GOO_LORA_RANK=4 GOO_EPOCHS=1 GOO_LEARNING_RATE=0.0001
GOO_SAVE_STATE=target/tune/run.pt target/tune/trainer train.ids valid.ids
target/tune/trainer export_lora target/tune/run.pt target/tune/adapter.pt
```

The loader reads `config.json` and a single safetensors file or
an index with local shards. It uses the same FP32 training layout
as the bundle loader. For an adapter checkpoint, any of the three
representations of the same base works at restart. Keep all model
files separate from data files, checkpoints and export paths.

To check the full workflow with local test models, run the
[optional training comparison](../../tests/rotary_directory_training.py)
in an environment with Transformers and safetensors. The tests
compare six updates, strict export and generated IDs against the
bundle workflow on both CPython hosts.

```sh
export GOO_PYTHON="$(command -v python3)" HF_HUB_OFFLINE=1
target/release/goo build workloads/rotary_lm -t python -o target/tune/rotary_lm.pyc
target/release/goo build workloads/rotary_train -t python -o target/tune/rotary_train.pyc
"$GOO_PYTHON" -I tests/rotary_training.py target/tune --directories
```

## Resume low-rank adapter training

Use the [same base bundle and token files](#fine-tune-local-llama-weights).
A positive rank trains [small projection factors](../rotary_lm/README.md#train-low-rank-adapters)
while the base stays frozen. Save the file `initial.pt` somewhere
stable. Here the input needs enough rows for multiple updates.

```sh
export GOO_INIT_LLAMA=initial.pt
export GOO_CORPUS_FORMAT=u16le GOO_EVAL_FORMAT=u16le GOO_SAMPLER=shuffle
export GOO_CONTEXT=64 GOO_EPOCHS=2 GOO_LEARNING_RATE=0.0001
export GOO_LORA_RANK=4 GOO_LORA_ALPHA=8 GOO_LORA_TARGETS=q_proj,v_proj
export GOO_SAVE_STATE=target/tune/run.pt
GOO_MAX_UPDATES=1 target/tune/trainer train.ids valid.ids
GOO_RESUME="$GOO_SAVE_STATE" target/tune/trainer train.ids valid.ids
target/tune/trainer export_lora "$GOO_SAVE_STATE" target/tune/adapter.pt
target/tune/trainer export_llama "$GOO_SAVE_STATE" target/tune/merged.pt
```

The default pair is query and value projections. Choose other
projections with `GOO_LORA_TARGETS`. The rank must fit every
selected input and output. The default alpha equals the rank,
giving scale one. The optimizer sees only trainable factors.

Keep `GOO_INIT_LLAMA` set for an adapter restart, generation and
both exports. Each command checks the FP32 base by content.
Changing one weight will fail even if all dimensions match. On
resume you can omit the three LoRA options. If supplied, they
must match the checkpoint. Keep the data and training settings
as for a [dense restart](#what-a-restart-keeps).

- `run.pt` contains optimizer and input progress plus an adapter
  record. `goo.rotary_train.lora` uses the same progress versions
  as a dense checkpoint. Its `adapter` field replaces `model`.
  It never contains the original base file path. The command
  reuses the base digest for periodic saves.
- `adapter.pt` contains just the [portable adapter](../rotary_lm/README.md#save-adapters-separately).
  Apply it to the same base in Python with `load_lora`. For a
  BF16 or FP16 source, call `.float()` on the imported Goo model
  before loading. Use `run.pt` for an exact restart.
- `merged.pt` is a complete dense Llama state dictionary. Load
  it with `source.load_state_dict(weights, strict=True)`.
  Allow memory for an independent dense decoder and the export.
  Keep the original base available for all other operations.

The [example](../../rfcs/0245-rotary-adapter-training.md#guide)
uses a tiny local Llama and runs entirely offline. The
[Transformers comparison](../../tests/llama_fine_tuning.py)
matched all 21 exported tensors after four CPU updates with a
largest absolute difference of 7.46 × 10⁻⁹. The
[command tests](../../tests/rotary_adapter_training.py) matched
all five intermediate restart points in a six-update run on CPU
and CUDA. They also checked BF16 computation with FP32 adapters.

On the shared-vocabulary [four-block example](../rotary_lm/README.md#train-low-rank-adapters),
a full CPU checkpoint after one update occupied 14,409,805 bytes.
The corresponding rank-four query and value checkpoint used
67,744 bytes. These are serialized file sizes on PyTorch 2.15.0.
The base and input data still need separate storage.

## Export a local model

Use `export_llama_dir CHECKPOINT OUTPUT` with an existing parent
and a fresh output name. Install `safetensors` for this command.
For an adapter run, keep `GOO_INIT_LLAMA` set to its original
base. The command merges the adapters before exporting. Partial
and complete training checkpoints both work.

```sh
GOO_EXPORT_SHARD_BYTES=1000000000 target/tune/trainer export_llama_dir target/tune/run.pt target/tune/decoder
```

Load the [resulting directory](../rotary_lm/README.md#export-a-local-llama-directory)
in the original Python project or as the start of another Goo
training run. It holds the FP32 weights and supported decoder
configuration, including the training window of `GOO_CONTEXT + 1`
positions. Keep your tokenizer and generation settings separately.

```python
from transformers import LlamaForCausalLM

model = LlamaForCausalLM.from_pretrained("target/tune/decoder", local_files_only=True)
```

Use `export_llama` when you already have a compatible Python
model and only need its replacement state dictionary. Keep the
training checkpoint for an exact restart.

## Share vocabulary weights

Set `GOO_TIE_EMBEDDINGS=1` before the first step to train one
vocabulary matrix for input and output. For a vocabulary of
65,536 and width 256, this removes 64 MiB of FP32 parameters and
128 MiB of AdamW moments. See the [model guide and measurements](../rotary_lm/README.md#share-vocabulary-weights).
This option works with chunked loss and activation checkpointing.

Keep the choice unchanged on resume. Generation reads it from
the configuration. The loader checks that the two vocabulary
keys in a tied snapshot have the same storage, offset and strides.
Cloning each tensor separately breaks the shared storage. Older
snapshots with separate matrices keep their existing behavior.

## Bound output memory

For a large vocabulary, set `GOO_LOSS_CHUNK_SIZE=128` before the
first step. Each call to the output layer then scores at most 128
token positions across all rows. Every position still sees the
entire vocabulary. The same limit applies to validation.

Keep the size unchanged at resume, including after a partial
epoch. It affects floating-point accumulation order. Generation
uses the normal output layer and needs no chunk setting. Existing
dense checkpoints keep the default of zero. The size works
independently of compact attention and gradient accumulation.
See the [loss rules](../causal_epoch/README.md#score-token-positions-in-chunks)
and [local timings](../loss_profile/README.md).

### Skip ignored positions

For [supervised fine-tuning](#train-on-prompt-and-completion-pairs)
with long prompts, set both options before the first step.

```sh
export GOO_LOSS_CHUNK_SIZE=128 GOO_PROJECT_TARGETS_ONLY=1
```

Training and validation still process the whole prompt but project
only the positions that predict completion tokens. This also skips
ignored padding for other input formats. Use the same settings
when resuming. Generation needs neither setting. Dense output
with a zero chunk size rejects this option. See the
[measurements](../loss_profile/README.md#measure-short-answers)
and [selection rules](../causal_epoch/README.md#skip-ignored-positions).

## Recompute block activations

Set `GOO_CHECKPOINT_BLOCKS=1` before the first step to retain
fewer activations. The decoder replays parts of the attention and
feed-forward layers during backward. Validation and generation
run normally. Combine this with `GOO_LOSS_CHUNK_SIZE` if the
output projection also uses too much memory. See the
[model rules](../rotary_lm/README.md#recompute-block-activations)
and [local measurements](../loss_profile/README.md#measure-activation-checkpointing).

Use the same value when resuming a run. The option defaults to
zero for older snapshots. Set `GOO_SAVE_STATE` separately to
write training progress to disk.

## Stop at an optimizer update

After preparing the [streaming inputs](#stream-a-collection-of-files),
stop the first process after update five. Resume with a native
executable. Run with the same device, precision and environment.

```sh
export CUDA_VISIBLE_DEVICES=""
export GOO_EPOCHS=2 GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=4
export GOO_CORPUS_FORMAT=shards GOO_SAVE_STATE=target/stream/partial.pt
GOO_MAX_UPDATES=5 GOO_SAVE_EVERY=2 target/release/goo run workloads/rotary_train -t python -- target/stream/train.json target/stream/held_out.md
GOO_RESUME="$GOO_SAVE_STATE" target/release/goo run workloads/rotary_train -t native -- target/stream/train.json target/stream/held_out.md
```

The first process saves at updates 2, 4 and 5. At the last of
these it has trained on 15 batches of eight rows. The next row
is 120, counting from zero. The next batch belongs to the last
quarter of a four-batch shuffle group. The new process reconstructs
that one group, then continues in order through the remaining groups.
The initial evaluation runs once across both processes.

```text
epoch 0  loss 5.758929  correct 19/4868
stopped after update 5 in epoch 1
resuming after update 5 in epoch 1
epoch 1  loss 2.948642  correct 1073/4868
epoch 2  loss 2.795025  correct 1246/4868
```

`GOO_MAX_UPDATES` counts **all** updates, including those before a
restart. Set a larger limit or omit it to continue. An equal limit
checks the checkpoint without advancing, and an earlier one fails.
A positive `GOO_SAVE_EVERY` needs a destination. Either option
works with `stream` or `shuffle`. The default `random` loader only
supports epoch checkpoints. A limit inside an epoch stops without
running validation. At the final step of an epoch the command first
validates and then saves once, even at a periodic save boundary.

Checkpoints cost a full serialization of the model and optimizer.
Choose an interval that balances write time against updates you can
afford to repeat. Every launch still verifies all input bytes.
Adding `--resume` to the [sparse-file test](#check-the-memory-bound)
uses the first two steps to save a partial epoch and reopens it
to take one more step. With 34 GiB the second scan took most of
the 29.42 seconds to restart and finish that update. The window
reads began at byte offsets 2,048 and 4,096. Peak process memory
through recovery was 649,448 KiB.

## Data and settings

By default the [loader](src/data.goo) reads raw bytes, including newlines and
zeroes, from separate files with at least two bytes each. A window
advances by `GOO_CONTEXT` bytes and includes one extra byte for the
last label. Adjacent windows share one byte. Each byte after the
first is scored exactly once. The loader keeps short rows and partial
batches, pads on the right, and marks real bytes with a Boolean mask.
The default `random` sampler shuffles training windows globally.
It keeps both converted files and their row views in CPU memory.
All three modes run with zero worker processes.

With the [first two files](#try-a-restart) and defaults the model has 115,008 parameters.
Each training epoch has 449 rows, 57 batches, 28,712 targets and
19 updates. The validation set has 77 rows and 4,868 targets.
Gradients accumulate as sums. Before each update the loop divides
by the actual target count in that group, then clips the norm.

| Environment | Default | Meaning |
| --- | ---: | --- |
| `GOO_EPOCHS` | 4 | Total epochs including any already completed |
| `GOO_SEED` | 42 | Nonnegative seed set before model construction |
| `GOO_CONTEXT` | 64 | Targets per window, from 1 to 8,192 |
| `GOO_SAMPLER` | `random` | Global random order, sequential `stream` or grouped `shuffle` |
| `GOO_CORPUS_FORMAT`, `GOO_EVAL_FORMAT` | `text` | `text` for bytes, `u16le` or `u32le` for packed IDs, `shards` for manifests, `pairs` for [supervised examples](#train-on-prompt-and-completion-pairs) in both files |
| `GOO_PROMPT_FIELD`, `GOO_COMPLETION_FIELD` | `prompt`, `completion` | Distinct JSON field names for `pairs` |
| `GOO_VOCAB_SIZE` | 256 or inferred | From 2 to 262,144 entries for packed IDs. Byte files use 256 |
| `GOO_TOKENIZER` | empty | Local tokenizer.json to check IDs and identify the tokenizer on restart. Required for text pairs and [text generation](#continue-a-text-prompt) |
| `GOO_SHUFFLE_BATCHES` | 8 | Batches per shuffle group, from 1 to 4,096. Used only in `shuffle` |
| `GOO_BATCH_SIZE` | 8 | Rows per batch |
| `GOO_LOSS_CHUNK_SIZE` | 0 | Shifted positions per output projection, from 1 to 2,147,483,647. Zero uses dense logits |
| `GOO_PROJECT_TARGETS_ONLY` | 0 | Set to 1 to [skip ignored positions](#skip-ignored-positions) in a chunked projection |
| `GOO_ACCUMULATE` | 3 | Batches per AdamW step, including a final partial group |
| `GOO_WIDTH`, `GOO_HEADS` | 64, 4 | Width must provide an even number of coordinates per query head |
| `GOO_TIE_EMBEDDINGS` | 0 | Set to 1 to [share input and output weights](#share-vocabulary-weights) |
| `GOO_KV_HEADS` | 0 | Positive divisor of `GOO_HEADS` for shared key/value heads. Zero uses one per query |
| `GOO_LAYERS`, `GOO_FF_WIDTH` | 2, 128 | Number of blocks and width of each gated feed-forward layer |
| `GOO_LEARNING_RATE` | 0.004 | Positive constant AdamW rate |
| `GOO_MAX_GRAD_NORM` | 1.0 | Set to zero to disable clipping |
| `GOO_DEVICE` | `cpu` | `cpu` or `cuda` for the first visible GPU |
| `GOO_PRECISION` | `fp32` | `bf16` enables autocast during each forward with FP32 weights |
| `GOO_CHECKPOINT_BLOCKS` | 0 | Set to 1 to [recompute block activations](#recompute-block-activations) during backward |
| `GOO_COMPACT_ATTENTION` | 0 | Set to 1 for [causal attention without a square mask](../rotary_lm/README.md#train-with-compact-attention) |
| `GOO_DETERMINISTIC` | 0 | Set to 1 to require [strict algorithms](../../packages/tensors/README.md#scope-deterministic-algorithms) |
| `GOO_SAVE_STATE` | empty | Write a checkpoint after each trained and validated epoch |
| `GOO_SAVE_EVERY` | 0 | Also save after every N global updates with a streaming sampler |
| `GOO_MAX_UPDATES` | 0 | Stop at this global update or the requested epoch, whichever comes first. Zero disables the cap |
| `GOO_INIT_LLAMA` | empty | Start from a [bundle](#fine-tune-local-llama-weights) or [directory](#start-from-a-local-directory), or supply the base for an adapter checkpoint |
| `GOO_EXPORT_SHARD_BYTES` | 5000000000 | Tensor payload limit per [export file](#export-a-local-model), with oversized tensors stored individually |
| `GOO_LORA_RANK` | 0 | [Train low-rank factors](#resume-low-rank-adapter-training) on the imported base |
| `GOO_LORA_ALPHA` | rank | Finite positive scale numerator |
| `GOO_LORA_TARGETS` | `q_proj,v_proj` | Comma-separated projection names |
| `GOO_RESUME` | empty | Resume from a trusted checkpoint |

To reduce the generation cache, train a new model with
`GOO_HEADS=8 GOO_KV_HEADS=2`. Each key/value pair then serves
four queries. Keep these settings for all restarts. Generation
loads the shape from the checkpoint. Existing full-width
checkpoints work with `GOO_KV_HEADS=0`. See the
[grouped attention guide](../rotary_lm/README.md#share-keys-and-values-across-query-heads)
for PyTorch requirements and measured storage.

For long windows, set `GOO_COMPACT_ATTENTION=1` before the first
update. The trainer pads on the right, so this skips constructing
a square mask without moving any tokens. It works with any sampler
or input format. Keep the setting for all restarts. The generation
commands read it from the saved configuration. See the
[example restart](../../rfcs/0229-compact-rotary-attention.md#guide)
and [memory measurements](../attention_profile/README.md).

For a GPU run, allow the desired device in `CUDA_VISIBLE_DEVICES`
before starting the process. Use a fresh checkpoint for the new
device. Strict mode may require `CUBLAS_WORKSPACE_CONFIG=:4096:8`.
Use BF16 only on hardware with suitable support. The CLI sets
PyTorch to one CPU thread. Its reproducibility checks assume the
same device and software stack.

## What a restart keeps

The [checkpoint](src/checkpoint.goo) includes weights, AdamW
moments and step counts, model configuration, settings, SHA-256
fingerprints of both inputs and PyTorch generator states. CUDA runs
include the CUDA generator state, and strict CUDA runs record the
cuBLAS workspace setting. Use trusted files only.

`goo.rotary_train` version 1 records a complete epoch with its
training and validation reports. The [reader](src/validation.goo)
checks the types and counts in both dictionaries, requires a finite
nonnegative loss and verifies accuracy against the correct count.
Missing or mistyped fields give `invalid checkpoint progress`.

Version 2 records a partial epoch.
Its `epoch` is the count of already validated training epochs.
Its `partial` dictionary keeps the current epoch's update, batch,
row, target and correct counts plus the unrounded loss sum. The
reader checks the expected number of targets from file lengths and
the group order. The checkpoint contains no shuffle buffer or
pending gradients. Both versions can [generate](#generate-from-saved-weights).

You may move an input file without changing its contents, change
the output path and raise `GOO_EPOCHS`. An earlier target fails.
An equal target performs no training, validation or save. Set both
path variables to continue updating the same file. The command
writes beside the destination and replaces it after serialization.
An interrupted epoch can be replayed from the previous checkpoint.
Save paths must have an existing parent and leave both inputs
untouched, including aliases through links.

With the [decoder wheel](../rotary_lm/README.md#run-a-small-training-job)
installed, you can inspect a dense checkpoint in Python.

```python
import torch
import rotary_lm

state = torch.load("target/rotary/model.pt", map_location="cpu", weights_only=True)
model = rotary_lm.make_decoder(**state["settings"]["config"])
model.load_state_dict(state["model"])
model.eval()
print(state["epoch"], state["updates"], state["validation"]["tokens"])
```

To predict more bytes, pass the restored model and a batch of
token IDs to [`rotary_lm.generate`](../rotary_lm/README.md#generate-from-padded-prompts).
Use the model's `max_length` as the limit on prompt width.

## Generate from saved weights

For packed data, see [the ID command](#run-a-tokenizer-end-to-end).
The following settings describe raw byte checkpoints.

After [the example run](#try-a-restart), send the whole prompt to
the model and save the response. Run in a shell with CPU PyTorch
and the defaults from the example.

```sh
printf 'The compiler ' > target/rotary/prompt.bin
GOO_SEED=73 GOO_TEMPERATURE=0.8 GOO_TOP_K=12 target/release/goo run workloads/rotary_train -t python -- generate target/rotary/model.pt target/rotary/prompt.bin target/rotary/result.bin
wc -c < target/rotary/result.bin
```

Both `-t python` and `-t native` produced 45 bytes in the tested CPU
environment. The result begins with the original 13 bytes. The
32 generated bytes show what this small model learned from one file.

```text
The compiler the the der aling efingupl onase
```

The [command](src/completion.goo) takes a checkpoint, a binary
prompt file and a destination. Use three distinct paths, including
through links. The prompt needs 1 through `max_length` bytes, or
1 through 65 in this example. The command reads at most one extra
byte to reject a longer file. The output can contain arbitrary
bytes. It keeps the supplied prefix and adds no separator or
newline. A successful request replaces the destination with a
private file. Failed requests leave the prior file in place.

Generation uses the saved FP32 weights. It builds the expected
parameter shapes on PyTorch's meta device and checks the tensors
before assigning their storage. It reads the whole trusted checkpoint
on CPU. It requires no corpus, additional training or network access.
Set `GOO_DEVICE=cuda` for a visible GPU. `GOO_DETERMINISTIC=1` works
as in training. Other training parameters come from the saved model
or have no effect on this request.

| Option | Default | Behavior |
| --- | ---: | --- |
| `GOO_NEW_TOKENS` | 32 | Maximum number of generated bytes. Zero copies the prompt |
| `GOO_KV_CACHE` | 1 | Zero chooses [full-prefix decoding](../rotary_lm/README.md#compare-full-and-cached-decoding) |
| `GOO_TEMPERATURE` | 0.0 | Zero for greedy decoding, a positive finite value for sampling |
| `GOO_TOP_K` | 0 | Zero uses all 256 scores. Values from 1 through 256 keep the best `k` |
| `GOO_SEED` | 42 | Seed for this request's generator |
| `GOO_STOP_ID` | −1 | Set to a byte from 0 through 255 to stop after generating it |

For example, `GOO_STOP_ID=10` includes the first generated newline
and then stops. A newline in the prompt has no effect. A window
that fills during generation keeps moving. Only the latest
`max_length` bytes inform each prediction.

The [Python example in RFC 0225](../../rfcs/0225-rotary-sampling.md#guide)
reproduces this request. With the same weights, options, PyTorch
version and device both hosts matched the reference bytes.
A seed can give different results on CPU and CUDA. The
[command tests](../../tests/rotary_completion.py) use binary prompts
and check early stopping, partial writes and invalid checkpoints.

## Verify the experiment

The [pair tests](../../tests/rotary_pairs.py) compare masked
batches, scored logits, gradients, updates and restarts with Python.
After training a small copy task they also generate two tokens from
each of 32 held-out prompts. The optional `--tokenizer` tests
include text pairs whose tokens would merge across the boundary
if the fields were encoded together.

The [text tests](../../tests/rotary_text.py) run with
[`--tokenizer`](#use-a-local-tokenizerjson) and compare independent
Python decoding, sampled IDs and cross-host dense and adapter
restarts. They cover different assignments at the same vocabulary
size, unassigned IDs and protected outputs.

The [ID tests](../../tests/rotary_tokens.py) compare packed and
raw representations, reproduce a mixed-width shuffled run on
both hosts, and exercise ID 262,143 on CPU and CUDA.

```sh
GOO_TEST_NATIVE=1 cargo test --release --locked --test rotary -- --ignored --nocapture
GOO_DEVICE=cuda GOO_TEST_NATIVE=1 cargo test --release --locked --test rotary -- --ignored --nocapture --test-threads=1
```

The [restart checks](../../tests/rotary_updates.py) stop after
each optimizer step and compare every remaining batch and update.
They also interrupt validation, writes and the optimizer. For the
two-document example, strict BF16 runs switched from native to
bytecode at update 49 and back at 67. All fields at update 92
matched the uninterrupted run on each device. Final validation
loss was 2.794524 on CPU and 2.795295 on CUDA.
See [RFC 0227](../../rfcs/0227-rotary-update-restarts.md).

The [reference loop](../../tests/rotary_training.py) compares all
16 batches and six updates of a small uneven corpus. It checks
padding, gradients, model and optimizer tensors, reports and random
states, then resumes in both directions. The CPU checks also inject
failed updates and partial writes. FP32 and BF16 passed on one CPU
and an RTX 3080 Ti with strict algorithms. The
[streaming checks](../../tests/rotary_streaming.py) compare unequal
files, repeated entries and partial groups to independently
constructed PyTorch batches. See [RFC 0226](../../rfcs/0226-rotary-streaming.md).

For seeds 42, 73 and 107 the [Python sample](../../examples/causal_epoch/host.py)
and Goo command printed the same five loss and correct-count pairs
per seed. One native epoch followed by three bytecode epochs
reproduced every saved field after 76 updates of uninterrupted
bytecode training. See [RFC 0222](../../rfcs/0222-rotary-training-command.md).
