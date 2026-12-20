# Dataset manifests and token files

Use `datasets::shards` to inspect or validate the layout of a dataset
with ordinary Goo code. The parser uses the portable standard library
and runs on Wasm, CPython and native Linux.

From a package in `workloads` add a local dependency to `Goo.toml`.

```toml
[dependencies]
datasets = { path = "../../packages/datasets" }
```

A manifest like [train_shards.json](../../workloads/byte_lm/train_shards.json)
lists files in processing order.

```json
[
  { "path": "train.txt" },
  { "path": "train.jsonl", "format": "jsonl", "field": "text" }
]
```

Each entry needs a nonempty `path`. Relative paths start in the
manifest's directory. Absolute paths stay absolute. The format
defaults to `text`. Use `u16le` or `u32le` for [packed tokens](#write-packed-tokens).
The optional `field` applies to `jsonl` alone
and defaults to `text`. Unknown keys, nested manifests, an empty
array and malformed entries return errors. Repeating a path includes
it again. The JSON document follows the [standard library's size and
depth limits](../../docs/standard_library.md#json).

- `read_manifest(path)` reads the JSON document.
- `parse_manifest(value, origin)` takes a parsed `std::json::Value` and
  the path of the manifest for resolving relative file names.
- Both return `Result<[Shard], str>`. A `Shard` contains a path and an
  `Encoding`. Match `Encoding::Text`, `Encoding::JsonLines(field)`,
  `Encoding::UInt16Le` or `Encoding::UInt32Le`. The `width()` method
  returns 1 for byte tokens and 2 or 4 for packed tokens.

These functions inspect the manifest without opening the data files.
The [inspection command](../../workloads/shard_plan/src/main.goo) prints
the resolved entries. Run it from the repository root.

```sh
goo run workloads/shard_plan -t wasm -- workloads/byte_lm/train_shards.json
goo test packages/datasets -t wasm
```

Use trusted manifests. The parser preserves `..` components and
absolute names, so a manifest can refer to files outside its own
directory. Consumers decide which locations are appropriate. The
[trainer](../../workloads/byte_lm/README.md#train-on-shards) additionally
checks the files and keeps validation and output paths separate.
See [RFC 0173](../../rfcs/0173-ordered-shards.md).

## Write packed tokens

To fit a vocabulary on training bytes and produce `u16le` files from
both splits, use the [byte-pair tokenizer](../bpe/README.md#fit-train-and-generate).

[`datasets::tokens`](src/tokens.goo) serializes lists of `int` on all
three targets. Choose a width that fits every ID. Both functions
return `Result<bytes, str>` and use unsigned little-endian order.
The output has no header or separator.

| Function | ID range | Matching Python `struct` format for one ID |
| --- | --- | --- |
| `pack_u16(ids)` | 0 through 65,535 | `"<H"` |
| `pack_u32(ids)` | 0 through 4,294,967,295 | `"<I"` |

```goo
use datasets::tokens::pack_u16;

fn main() {
  assert(pack_u16([1n, 257n, 511n]) == Result::Ok(b"\x01\x00\x01\x01\xff\x01"));
  assert(pack_u16([65536n]).is_err());
}
```

A block can produce at most 16 MiB. The input list and temporary
encodings need additional memory. For a large dataset, process
smaller blocks with [`write_bytes` and `append_bytes`](../../docs/standard_library.md#files)
or keep your current Python tokenizer. Vocabulary limits are specific
to the model that consumes the file.

The [sample producer](../../workloads/token_ids/src/main.goo) writes 64
IDs to a path of your choice. It replaces the file if it exists.

```sh
goo run workloads/token_ids -t wasm -- tokens.bin
```

See [the training guide](../../workloads/byte_lm/README.md#train-on-packed-token-ids)
for a compatible Python example and [RFC 0174](../../rfcs/0174-packed-token-ids.md)
for the interchange rules.

## Prepare independent causal examples

[`datasets::collation::causal_batch`](src/collation.goo) prepares
one example per row for next-token prediction. It returns
`Result<([[i32]], [[i32]]), str>`. For each input row, the last
token appears only in the targets. The longest row sets the width.
Short rows receive `pad_id` on the right in the inputs and `-100`
at the corresponding target positions.

```goo
use datasets::collation::causal_batch;

fn main() {
  let rows = [[3, 4, 5, 6], [8, 7]];
  let pair = causal_batch(rows, 9, 3, pad_id: 7, prompt_lengths: [2, 1]);
  let inputs = [[3, 4, 5], [8, 7, 7]];
  let targets = [[-100, 5, 6], [7, -100, -100]];
  assert(pair == Result::Ok((inputs, targets)));
  assert(causal_batch([[3]], 9, 3).is_err());
}
```

`pad_id` defaults to zero. An omitted or empty `prompt_lengths`
scores every prediction. Otherwise supply a positive prompt length
for each row and leave at least one completion token per row.
The first completion token counts. In the example, predicting `4`
from `3` is excluded because both belong to the prompt.

Use vocabulary size 2 through 262,144 and context 1 through 8,192.
All IDs including the pad ID must be nonnegative and less than the
vocabulary size. A batch has 1 through 4,096 rows, each containing
2 through `context + 1` IDs. Either padded matrix can contain at
most 4,194,304 positions. These checks precede padding. Bound
incoming data separately to fit the available memory.

The [PyTorch collators](../../workloads/byte_lm/README.md#train-on-independent-examples)
use this same portable function. See [RFC 0197](../../rfcs/0197-causal-batches.md).
