# Dataset manifests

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
defaults to `text`. The optional `field` applies to `jsonl` alone
and defaults to `text`. Unknown keys, nested manifests, an empty
array and malformed entries return errors. Repeating a path includes
it again. The JSON document follows the [standard library's size and
depth limits](../../docs/standard_library.md#json).

- `read_manifest(path)` reads the JSON document.
- `parse_manifest(value, origin)` takes a parsed `std::json::Value` and
  the path of the manifest for resolving relative file names.
- Both return `Result<[Shard], str>`. A `Shard` contains a path and an
  `Encoding`. Match `Encoding::Text` or `Encoding::JsonLines(field)`.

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
