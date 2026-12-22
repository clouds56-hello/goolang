# RFC 0159 · Bounded file I/O

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Standard library](0140-standard-library.md), [lazy iteration](0156-lazy-iteration.md), [paths](0157-lexical-paths.md), [host bindings](0158-process-inputs.md)

## Problem

A corpus can contain billions of bytes. A script should be able to inspect
a few records, create a split or read a small configuration file without
loading a whole dataset or depending on Python.

## Guide

Save as `inspect.goo` and run `goo run inspect.goo -- sample.txt` with a
file containing exactly `abcde`. No newline follows the final byte.

```rust
use std::env::arg;
use std::fs::{read_chunks, IoError};

fn inspect(path: str) -> Result<int, IoError> {
  let mut total = 0n;
  for chunk in read_chunks(path, 3) {
    let data = chunk!;
    println(data.len());
    total += int(data.len());
  }
  Result::Ok(total)
}

fn main() {
  println(inspect(arg(0).unwrap_or("sample.txt")));
}
```

```text
3
2
Result::Ok(5)
```

`let offset: i32 = 4294967296;` exceeds the range of `i32`. Write
`let offset = 4294967296n;` and use `read_at(path, offset, 32)` for
a wide byte offset. A chunk can split a UTF-8 sequence. Use `read_text` on a small
text file or retain the trailing partial sequence across chunks.

## Rules

- `std::fs` uses UTF-8 `str` paths as supplied, relative to the host's
  working directory or absolute. An empty path or embedded NUL yields
  `IoError::InvalidPath`. Pass `str(path)` for a `std::path::Path`.
  There is no implicit normalization, directory creation or globbing.
  The contract covers ordinary regular files. Symlinks follow host rules.
- `read_bytes(path)` returns `Result<bytes, IoError>`. `read_text(path)`
  returns `Result<str, IoError>` with strict UTF-8 and preserves BOMs,
  NULs and line endings. Invalid input gives `InvalidUtf8`. Both reject
  files larger than the scalar limit of 16 MiB with `TooLarge`. The
  predicate `data.is_utf8()` tests bytes, byte arrays and byte views
  without trapping. Existing `decode()` retains its strict behavior.
- `read_at(path, offset: int, size: i32)` reads at most `size` bytes
  starting at a zero-based byte offset, returning `Result<bytes, IoError>`.
  Accept offsets from zero through 2^53 − 1, exactly representable on all
  hosts, and sizes from zero through 16 MiB. Reject other ranges with
  `InvalidRange` before reading. Check the file even for a zero-byte read.
  At and beyond EOF the successful value is empty.
- `read_chunks(path, size)` returns an
  `Iter<int, Result<bytes, IoError>>`. Reading starts with the first
  step. Each step closes the file before returning up to `size` bytes.
  A short final chunk is included. EOF adds no item. Any failure, including
  an invalid chunk size (zero, negative or above 16 MiB), yields one error
  and ends that cursor. Breaking early requires no cleanup. Replaying a
  cursor reads again. Use stable files for a consistent traversal.
- `write_bytes(path, data)` replaces the file. `append_bytes(path, data)`
  writes at the end. Both create missing files and return
  `Result<(), IoError>`. `write_text` and `append_text` encode UTF-8
  without adding a newline. Empty writes still create or truncate where
  appropriate. Writes are synchronous and may partially succeed before an
  error. They provide neither atomic replacement nor a durability guarantee.
- Other named errors are `NotFound`, `PermissionDenied`, `IsDirectory`,
  `NotDirectory` and `Unsupported`. `Other(i32)` preserves a positive
  host error number. Use Linux errno values on the binding boundary,
  with 5 for unknown I/O failures, 22 for invalid arguments, 27 for an
  oversized read and 95 for unsupported file kinds.
- Closed bindings are `host::read_file` with
  `fn(str, int, i32) -> Result<bytes, i32>` and `host::write_file` with
  `fn(str, bytes, bool) -> i32`. A read limit of −1 requests all bytes
  from the given offset up to the scalar limit. The write flag selects
  append. Zero indicates a successful write. Bad raw arguments cannot
  request unbounded allocation or pass a truncated path to the OS.
- The bytecode emitter uses standard CPython file operations in isolation.
  Linux native uses the OS directly. A linked Wasm guest requests only
  `goo.read_file(path, offset, limit, destination, capacity)` and/or
  `goo.write_file(path, data, append)` as needed. All values are `i32`.
  Paths and data reference a byte length followed by payload. The offset
  points to a length-prefixed signed little-endian integer. A read with
  zero destination and capacity queries the length. A nonempty result
  requires a second call with that capacity and the same return length.
  Reads report errors as negative errno. Writes return the binding status.
  Refuse invalid lengths and inconsistent positive replies. The CLI host
  uses its own filesystem permissions. Custom hosts choose what to expose.

## Alternatives and costs

An open descriptor shared across iterations supports nonseekable streams
and avoids reopening, but requires rules for close, aliasing and cursor
replay. A path and an offset keep a copyable cursor small and put the
resource lifetime inside each host call. Two Wasm calls leave room for a
file to change before the read completes. A mismatch must fail safely.

## Compatibility

Existing code and artifacts without reachable file operations need no new
imports. The UTF-8 predicate follows existing scalar operation lookup.
Each file function is an ordinary lexical import.

## Verification

Run the guide and a corpus tool on all supported hosts, including
isolated Python and standalone native. Verify text and binary round trips,
empty writes, append, EOF, invalid UTF-8, host errors, bad signatures,
lazy evaluation and early exit. Read a sparse file beyond 4 GiB, check
the 16 MiB boundary and inspect custom Wasm requests under collection.

## Open questions

Persistent handles, directory traversal, asynchronous I/O, standard input
and incremental text decoding can extend this API separately.

## Decision and evidence

Accepted bounded reads with path-based replay. This keeps early exits
simple and makes the memory cost of scanning explicit. The
[Goo library](../std/src/fs.goo) wraps two host operations and implements
the cursor through `unfold`. The [corpus tool](../examples/corpus_stats.goo)
handles UTF-8 and CRLF split across reads when counting training windows.

[CLI cases](../tests/cli/files.rs) exercise the guide, binary round trips,
the 16 MiB boundary and a sparse file past 4 GiB. The
[Wasm embedding tests](../tests/wasm/files.rs) force collection, test
short reads, reject bad lengths and check that early termination performs
no extra I/O. The [Python tests](../tests/python.rs) inject failures and
interrupts, check descriptor cleanup and compare the UTF-8 predicate
against CPython. Self-review covered debug, release and clean builds,
standalone Linux native, Node, Bun and CPython 3.12 through 3.14.
