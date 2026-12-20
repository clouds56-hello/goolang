# RFC 0190 · Streaming byte-pair encoding

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Byte pairs](0188-byte-pair-encoding.md), [packed IDs](0174-packed-token-ids.md)

## Problem

A training shard can be far larger than a tokenizer's working set.
Encoding each read independently can change the output. With rules
`aa → 256` and `256 256 → 257`, two independent reads of three and
one byte from `aaaa` produce `[256, 97, 97]`. The whole file gives
`[257]`. Varying the read size would silently change the training
examples and restart position.

## Guide

Pass the returned state to the next call, and finish once per logical
file. Concatenate the emitted IDs in order. The final call can include
the last input or just flush the pending symbols.

```rust
use bpe::lib::{train, encode_chunk};

fn main() {
  let Result::Ok(vocab) = train(b"aaaaaaaa", 258) else { assert(false); return; };
  let Result::Ok((a, carry)) = encode_chunk(b"aaa", vocab) else { assert(false); return; };
  assert(a == []);
  assert(encode_chunk(b"a", vocab, carry, true) == Result::Ok(([257n], b"")));
  assert(encode_chunk(b"", vocab, carry, true) == Result::Ok(([256n, 97n], b"")));
  assert(encode_chunk(b"", vocab, b"bad").is_err());
}
```

The same call in an installed Python package can use named arguments.

```python
import goo_bpe

vocab = goo_bpe.train(b"aaaaaaaa", limit=258)
ids, state = goo_bpe.encode_chunk(b"aaa", vocab)
more, state = goo_bpe.encode_chunk(b"a", vocab, state, final=True)
assert ids + more == [257] and state == b""
packed, state = goo_bpe.encode_packed_chunk(b"aaaa", vocab, final=True)
assert packed == b"\x01\x01" and state == b""
```

Use `goo run workloads/prepare_tokens -t wasm -- encode merges.bpe train.txt train.bin 32768`
for 32 KiB reads. Using a different read size with a fresh output
must give the same bytes. Passing zero is an error.

## Rules

- Add `encode_chunk(data: bytes, vocab: bytes, state: bytes = b"", final: bool = false) -> Result<([int], bytes), str>`
  to `bpe::lib`. Apply the same Python defaults and error conversion
  as `train`. Preserve all existing APIs. Validate the vocabulary even
  on an empty read. Limit each chunk to 256 KiB. The caller may have
  many independent encodings in flight.
- Add `encode_packed_chunk` with the same arguments and
  `Result<(bytes, bytes), str>`. The first value is exactly the result
  of packing that call's IDs as unsigned little-endian 16-bit values.
  Use the same state across both functions. A client writing model
  files can avoid constructing a list and converting each integer.
- The state belongs to one exact vocabulary. An empty state starts
  an encoding. Other states contain the vocabulary followed by one
  bit per rule, least significant bit first, with zero padding in
  the last byte. Check the size, vocabulary and unused bits. Treat
  states as opaque values returned by the package. These checks
  cannot establish that a caller supplied the correct prior state
  for a file. Reusing a value in two branches must be safe.
- Process merge rules in order. For rule `(a,b) → c`, prepend `a` if
  that rule was waiting. Replace all non-overlapping matches as
  usual. Unless final, hold back the last symbol if it is `a` and
  set that rule's bit. Forward everything else to the next rule.
  Pending symbols can exist at several stages at once. An empty
  non-final call must leave the stream's meaning unchanged. A final
  call flushes every stage, returning an empty state.
- Each stage can only need its last unpaired left symbol. A completed
  replacement is a fresh ID, so it cannot be the left symbol of that
  rule. This also handles runs where `a == b`. By applying the same
  argument at every stage, the concatenated output equals one
  whole-input encoding. At most one symbol per rule can join the
  next chunk. A block of 262,144 bytes and 65,280 rules yields at
  most 327,424 IDs, safely within the portable packer's limit.
- `prepare_tokens encode VOCAB INPUT OUTPUT [CHUNK_BYTES]` defaults
  to 65,536 bytes. Accept one to six ASCII decimal digits for a
  size from 1 to 262,144. Read only
  bounded ranges of the source. Accumulate counts and offsets as `int`
  using the actual bytes read, and reject offsets beyond the file API
  range. Write packed little-endian 16-bit IDs in order. Empty input
  creates an empty file. Preserve existing output summaries and
  `fit` behavior.
- Assume a stable input, regular files and one writer. Reject invalid
  options, a bad vocabulary, missing input and existing output before
  writing. Never reuse a source or vocabulary as the destination.
  Report a read or write error immediately. A later error may leave
  partial output. Use a fresh path for the retry. No atomic creation
  or replacement guarantee.

## Alternatives and costs

A fixed overlap in bytes misses very deep rules or runs of repeated
symbols. Holding back an unbounded suffix defeats streaming. This
design requires one pass per rule per block and a state linear in
vocabulary size. Small reads cost more setup and file operations.
The single-call functions remain useful for short inputs.

The original prototype passed each emitted list to `pack_u16`.
Under concurrent tests, packing during encoding reduced one 3 MiB
CPU run at 64 KiB reads from 20.7 to 2.2 seconds and peak memory
from 20.1 to 5.9 MiB. This motivates a second return format.
Compare both against independent integer packing, including invalid
states and mixed calls.

## Compatibility

No new language or host features. Keep vocabulary, token and trainer
checkpoint formats unchanged. Use the same Goo code for Wasm, Linux,
Python bytecode and extension modules. The file command can now
process inputs larger than the in-memory limit.

## Verification

Compare arbitrary partitions with an independent encoder. Check empty
calls, overlaps, carry chains, mismatched vocabularies, padding and
invalid lengths. Exercise both Python modules, native and Wasm clients,
I/O errors and a file above 2 MiB. Compare packed bytes and resumed
training state across chunk sizes. Report CPU memory and throughput
for different file and read sizes.

## Open questions

Large-corpus fitting, crash-safe publication and cached compiled
rules can be evaluated independently.

## Decision and evidence

Implemented [per-stage carry](../packages/bpe/src/stream.goo) and
[bounded file reads](../workloads/prepare_tokens/src/main.goo).
[Both Python targets](../tests/bpe.py) match independent whole-input
merges over random and exhaustive splits. The [portable commands](../tests/cli/bpe.rs)
check empty input, fresh files, incomplete characters, exact-size
blocks and invalid sizes.

The [large-file test](../tests/token_stream.py) verified all 840,854
IDs on Wasm, CPython and native Linux. The uninterrupted and resumed
runs matched weights, optimizer, generators and the exact shuffled
cursor. It keeps each corpus stable across the restart. Replacing
a file with identical bytes correctly triggered the trainer's changed
modification time check.

[Linux measurements](../packages/bpe/README.md#measure-streaming-cost)
compare two file sizes and three read sizes. The script samples the
encoder process directly because a child wait status can include
the parent's resident memory before the encoder starts.
