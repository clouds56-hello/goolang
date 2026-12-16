# RFC 0032 · Uppercase and lowercase conversion

**Status** Proposed
**Opened** 2026-12-16
**Related work** [Text and binary methods](0021-text-methods.md), [character codes](0031-scalar-conversion.md), [scalar expansion](0012-scalar-expansion.md)

## Problem

User-facing labels need Unicode case conversion. Protocol tags stored in byte arrays often need just ASCII. The answer should stay the same across the constant evaluator, WebAssembly and every supported Python bytecode version. For example, native lowercase conversion of `"\u{1c89}Σ"` differs on CPython 3.12 and 3.14, including the choice of sigma.

## Guide

```rust
const HEADING: str = "Straße".upper();

fn main() {
  println(HEADING, "ΟΣ".lower(), lower("ΟΣΑ"));
  let dotted = "İ" |> lower;
  println([ord(c) for c in dotted]);
  let mut tag: bytearray = b"gOo\xff";
  let saved = memoryview(tag);
  tag = tag.upper();
  println(tag.hex(), saved.lower().hex(), saved.hex());
}
```

This prints

```text
STRASSE ος οσα
[105, 775]
474f4fff 676f6fff 674f6fff
```

`b"\xc3\xa9".upper()` leaves both octets unchanged. For UTF-8 text, `b"\xc3\xa9".decode().upper().encode()` yields the bytes for `"É"`.

## Rules

- `upper(value)` and `lower(value)` each accept a single `str`, `bytes`, `bytearray` or `memoryview`. Ordinary calls, receivers and pipes evaluate the input once and respect existing name resolution. Scalar constants can use either operation.
- For text apply the [Unicode 16.0 default case algorithms in section 3.13](https://www.unicode.org/versions/Unicode16.0.0/core-spec/chapter-3/). Use full, locale-independent mappings, including expansions. Preserve the original order. There is no normalization. No host locale or later character assignment changes the result.
- For lowercasing `Σ`, examine the original text. Skip case-ignorable characters on each side, including any that are also cased. Use `ς` if the preceding significant character is cased and the next significant character is absent or uncased. Use `σ` in every other context. For instance, `"AΣ'B"` becomes `"aσ'b"`.
- For binary data map ASCII `A` through `Z` or `a` through `z` only. Other octets are preserved. The result keeps the input type, except that a view yields `bytes`. Every operation preserves the original sequence and earlier snapshots.
- Check the 16 MiB result limit in UTF-8 bytes or raw octets. This includes expansions. Constant failures are reported while checking the package. Runtime failures use ordinary target traps or exceptions.

## Alternatives and costs

Using host string methods everywhere is compact. It gives different results as the supported hosts adopt different Unicode versions. A per-scalar mapping alone misses final sigma. A pinned mapping and two character properties keep the targets in agreement at the cost of tables and context checks. ASCII-only conversion remains available by choosing binary data.

## Compatibility

These are ordinary built-ins. Existing functions and callable record fields keep their meaning. No new keywords, host layouts or dependencies on a Python installation at compile time are required.

## Verification

Run the guide and compare every scalar's full mappings, including expansions and newer assignments. Check sigma at boundaries, across ignorable runs, next to newly cased characters and in consecutive occurrences. Cover every byte value, saved views, exact and excessive resource limits, constants, public functions, diagnostics and package permutations on both targets.
