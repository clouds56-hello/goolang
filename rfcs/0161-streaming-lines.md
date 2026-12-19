# RFC 0161 · Streaming text and JSON Lines

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Lazy iteration](0156-lazy-iteration.md), [files](0159-file-io.md), [JSON](0160-json.md)

## Problem

A training shard with one document per line can be much larger than the
memory available to its reader. Splitting chunks independently loses
records and can cut through UTF-8 characters or a CRLF pair. Users need
to process a prefix, diagnose a bad record and keep the next good one.

## Guide

Save the following as `rows.jsonl`. The second line contains a trailing
comma. Remove it to make that record valid.

```text
{"text":"一"}
[1,]
{"text":"three"}
```

Save this program as `rows.goo` and run `goo run rows.goo -- rows.jsonl`.

```rust
use std::env::arg;
use mod std::json;

fn main() {
  let path = arg(0).unwrap_or("rows.jsonl");
  let mut line = 0n;
  for row in json::read_lines(path).take(3) {
    line += 1n;
    match row {
      Result::Ok(doc) => {
        let text = doc.get("text").and_then(v => v.as_str());
        println(line, text.unwrap_or("missing text"));
      },
      Result::Err(error) => { println(line, error); },
    }
  }
}
```

```text
1 一
2 JsonError::InvalidSyntax(3)
3 three
```

## Rules

- `std::fs::read_lines(path: str)` returns
  `Iter<LineState, Result<str, IoError>>`. Its state is an implementation
  detail. Use the cursor directly or compose it with `map`, `filter`
  and `take`. Creating a cursor or taking zero items performs no I/O.
- Each request consumes one line, using up to 64 KiB per file read.
  As with `read_chunks`, each read closes its file. A cursor may keep
  unread bytes from the last block. An early exit leaves no open handle.
  Retaining the initial cursor and traversing it again reopens the path.
  Keep the file stable during one traversal.
- Recognize LF, CR and CRLF, including CRLF crossing a block boundary.
  Remove the terminator. Preserve blank lines, NUL, BOM and every other
  character. Yield an unterminated final line once. A final terminator
  adds no extra line. An empty file yields nothing.
- Decode strict UTF-8 per complete line. A malformed line yields
  `IoError::InvalidUtf8` once, then traversal can continue. A file error
  replaces any partial line with one error and ends iteration. A line
  longer than `fs::MAX_READ` bytes excluding the terminator produces
  `IoError::TooLarge` and ends iteration. The file itself can be larger.
- `std::json::read_lines(path: str)` returns
  `Iter<LineState, Result<Value, JsonError>>`. Parse each successful
  text line with `loads`. Offsets count UTF-8 bytes from the start of
  that line. Blank lines are invalid JSON. A JSON error consumes only
  its own line. File errors become `JsonError::Io(error)`.
- All targets use ordinary Goo code and existing file reads, without any
  extra host operations. Consumption order and error behavior are the
  same on every host.

## Alternatives and costs

Using a persistent descriptor could reduce repeated open calls. It would
also require rules for shared position, early exit and disposal of a
retained cursor. Bounded reads let a caller keep a cursor without
retaining a handle. A single very long record still needs space for that
record. The line limit prevents an unbounded search for a delimiter.

Splitting an entire string with `splitlines` needs a whole-file read
and recognizes more separators, including U+2028 inside a JSON string.
A byte-oriented reader can restrict delimiters to the three supported
forms before decoding.

## Compatibility

No changes to existing calls or syntax. Both modules use the name
`read_lines`. Import a module or rename a binding when using both in
one scope. There is no implicit import.

## Verification

Run the guide and an example that checks training data on all hosts.
Compare lines with an independent reader. Include blank lines, no final
newline, malformed bytes and malformed documents, newlines and UTF-8
split across blocks, exact and excessive line sizes, missing files,
replay and early exit. Check memory on progressively larger shards.

## Open questions

Byte offsets for resuming, custom delimiters, skipping overlong lines and
a dedicated JSON Lines writer can be separate proposals.

## Decision and evidence

Implemented in [fs](../std/src/fs.goo) and [json](../std/src/json.goo).
A single cursor keeps a normalized block and the next raw byte offset.
Only a line spanning blocks needs to join its fragments. Both functions
work with the existing iterator adapters and file host operations.

The [CLI tests](../tests/cli/lines.rs) run the guide and the
[training data inspector](../examples/jsonl_stats.goo) on native Linux,
CPython 3.12 through 3.14 and both Wasm hosts. They compare generated
input with a whole-file reference, exercise the 16 MiB boundary and
check replay, invalid data and split scalars. The
[Wasm host test](../tests/wasm/files.rs) counts calls and injects a
read error after a partial line while forcing garbage collection.

In a local scan of 512-byte CRLF records, observed peak resident memory
was 3.7 MiB on native Linux and 10.0 MiB on CPython 3.14 for both a
1 MiB file and a 128 MiB file. These observations depend on the host,
line size and consumer.
