# Train a byte-pair tokenizer

Learn merge rules from **training bytes only**. Save the resulting
vocabulary next to the checkpoint and use it for every other split
and prompt. Two vocabularies with the same size can give a token
entirely different meanings. A vocabulary can reveal fragments of
its training data.

The [library](src/lib.goo) and [preparation command](../../workloads/prepare_tokens/src/main.goo)
run on Wasm, native Linux or CPython. They need no tokenizer or
machine learning dependencies. The training example uses PyTorch.

## Use a vocabulary in Goo

From a sibling package in `packages` add this to `Goo.toml`.

```toml
[dependencies]
bpe = { path = "../bpe" }
```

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

All four functions return `Result<T, str>`. From Python, the same
names return the successful value or raise `ValueError` for a Goo
error. Use `bytes` for both the original data and the vocabulary,
and a list of integers for token IDs.

| Function | Successful value |
| --- | --- |
| `train(data, limit=512)` | Vocabulary bytes with up to `limit` entries, including the 256 original bytes |
| `vocab_size(vocab)` | Actual number of entries after checking the file |
| `encode(data, vocab)` | IDs after applying all merge rules in order |
| `decode(ids, vocab)` | Original bytes represented by the IDs |

Use a limit from 256 to 65,536. Training stops early if no adjacent
pair occurs twice. Each round counts overlapping pairs and chooses
the most frequent. Break ties by the smaller left ID, then smaller
right ID. Replace matches from left to right without overlap. For
`aaa`, the count is two and only the first `aa` merges.

Each new byte sequence starts with its own boundary. The tokenizer
preserves all bytes, including incomplete UTF-8, and adds no special
tokens. Fitting and encoding accept up to 2 MiB per call. Decoding
accepts up to 2,097,152 IDs and produces up to 2 MiB. Available host
memory can limit these further. Fitting sorts adjacent pairs again
for each rule. Use a small representative training sample.

The [file](src/format.goo) starts with `b"GBPE\x01"`. Each following
record is a pair of unsigned little-endian 16-bit IDs. Record zero
defines ID 256. Every rule must be unique and refer only to earlier
IDs. See [RFC 0188](../../rfcs/0188-byte-pair-encoding.md) for the
format and [the packer](../datasets/README.md#write-packed-tokens)
for writing model inputs.

## Fit, train and generate

Run these commands at the repository root with a fresh `target/bpe`
directory, Goo on your path and a matching CPython with PyTorch.
On other hosts replace `target/bpe/prepare` with
`goo run workloads/prepare_tokens -t wasm --` and skip the native build.
The command checks for existing paths before writing and assumes a
single writer. The trainer uses the **reported** vocabulary size,
which reaches 320 on this input.

```sh
mkdir -p target/bpe
git show f97736c:docs/targets.md > target/bpe/train.md
git show f97736c:docs/macros.md > target/bpe/held_out.md
goo build workloads/prepare_tokens -t native -o target/bpe/prepare
target/bpe/prepare fit target/bpe/train.md 320 target/bpe/merges.bpe
target/bpe/prepare encode target/bpe/merges.bpe target/bpe/train.md target/bpe/train.bin
target/bpe/prepare encode target/bpe/merges.bpe target/bpe/held_out.md target/bpe/valid.bin
GOO_VOCAB_SIZE=320 GOO_CORPUS=target/bpe/train.bin GOO_CORPUS_FORMAT=u16le \
  GOO_EVAL_CORPUS=target/bpe/valid.bin GOO_EVAL_FORMAT=u16le \
  GOO_WIDTH=64 GOO_FF_WIDTH=256 GOO_LAYERS=2 GOO_CONTEXT=64 \
  GOO_LOSS_LAYOUT=flat GOO_DEVICE=cpu GOO_STEPS=128 GOO_SAVE_STATE=target/bpe/small.pt goo run workloads/byte_lm -t python
```

To import both packages into the same project, build wheels for
your interpreter. These commands use CPython 3.14 with PyTorch
already installed. A supported Linux build can also use
`-t extension` for either wheel and install the corresponding
platform-specific file.

```sh
goo wheel packages/bpe --out-dir target/wheels
goo wheel workloads/byte_lm --out-dir target/wheels
python3 -m pip install --no-index target/wheels/goo_bpe-0.1.0-cp314-none-any.whl target/wheels/byte_lm-0.1.0-cp314-none-any.whl
```

Load a trusted checkpoint, sample 24 IDs and decode once at the end.
The model can stop partway through a UTF-8 character. Keep the raw
bytes if you need to round-trip them.

```python
from pathlib import Path
import torch
import byte_lm
import goo_bpe

vocab = Path("target/bpe/merges.bpe").read_bytes()
model = byte_lm.load_checkpoint("target/bpe/small.pt")
assert goo_bpe.vocab_size(vocab) == model["tokens"].num_embeddings
prompt = b"The "
ids = torch.tensor([goo_bpe.encode(prompt, vocab)], dtype=torch.long)
output = byte_lm.generate(model, ids, max_new_tokens=24, temperature=0.8, top_k=16, seed=42)
text = goo_bpe.decode(output[0].tolist(), vocab)
assert text.startswith(prompt)
print(text.decode("utf-8", errors="replace"))
```

This checks a complete training and inference path. The tiny model
still produced fragments like `The the comalas`. On one seed, the
validation loss was 4.090 at update 128 and rose to 4.318 at 512
while the training loss continued to fall. This example uses the
first held-out ID as context and scores 3,453 predictions.

## Compare vocabularies

The [benchmark](../../scripts/benchmark_bpe.ts) uses the same two
files and a separate newline ID as the initial validation context.
This lets each model score **every** held-out byte, including the
first token. It divides mean validation loss times the number of
predictions by the original byte count and by `ln(2)`. The result
measures bits per source byte for this tokenization. Comparing
perplexity across tokenizers would change the unit.

```sh
cargo build --release --locked
bun run scripts/benchmark_bpe.ts target/bpe/train.md target/bpe/held_out.md
```

One Linux x86-64 run used a Ryzen 9 5900X, CPython 3.14 and one
PyTorch CPU thread with other tests running. Training used 28,713
bytes and validation used 4,869. The two-layer model had width 64,
four heads and feed-forward width 256. Each seed (42, 43 and 44)
ran 128 updates of 16 rows of 64 predictions. Times for fitting
and encoding the training input are single observations with process
startup. Training times are medians and scores are means.

| Entries | Training IDs | Held-out IDs | Fit (ms) | Encode (ms) | Training (s) | Bits/byte |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 256 | 28,713 | 4,869 | 42 | 268 | 4.70 | 4.426 |
| 320 | 18,957 | 3,454 | 1,954 | 165 | 4.74 | 4.207 |
| 512 | 13,302 | 2,767 | 6,810 | 127 | 5.43 | 4.060 |

Both learned vocabularies scored better than raw bytes on all three
seeds. The largest reduced held-out token count by 43.2%, yet the
packed 16-bit IDs took 5,534 bytes, more than the original file.
At a fixed number of updates, merged tokens expose the model to more
source bytes and larger vocabularies add parameters. The measurements
describe this small workload. They do not isolate the effect of
tokenization or predict throughput on another machine.

## Verify the implementation

```sh
goo test packages/bpe -t wasm
cargo test --locked --test cli -- bpe::
goo build packages/bpe -t python -o target/bpe/goo_bpe.pyc
python3 -I tests/bpe.py target/bpe --limits
```

The [reference checks](../../tests/bpe.py) compare independent
fitting and encoding on arbitrary bytes. The optional limits suite
includes the deepest permitted vocabulary and a short file whose
full expansion would exceed the output limit. [Installed clients](../../tests/wheel_install.py)
exercise both wheel types after removing the package sources.
