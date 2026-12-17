# RFC 0087 · Translation tables for text and bytes

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Dictionaries](0010-keyed-collections.md), [Byte arrays and views](0011-ranges-and-buffers.md), [Expansion limits](0012-scalar-expansion.md), [Text methods](0021-text-methods.md), [Unicode scalars](0031-scalar-conversion.md), [Associated functions](0056-associated-functions.md), [Uniform calls](0083-uniform-calls.md)

## Problem

A search key may need several changes at once, such as folding accented letters and dropping punctuation. A chain of replacements can process its own output. Swapping `a` and `b` that way requires a temporary marker. Binary protocols also use fixed mappings where processing each input octet once matters.

## Guide

```rust
fn main() {
  let mut rules = str::maketrans("é–", "e-", "!");
  rules[ord("ß")] = "ss";
  println("Straße–café!".translate(rules));

  let expand = str::maketrans({"a": "ab", "b": "x", "·": ""});
  println(translate("a·b", expand));

  let table = bytes::maketrans(b"ab", b"bc");
  let data: bytearray = b"a-b!";
  let before = data.memoryview();
  let changed = data.translate(table, b"-");
  println(changed.hex(), before.translate(None, b"!").hex());
}
```

```text
Strasse-cafe
abx
626321 612d62
```

The text table maps code points to replacement strings. An empty string deletes a character. In the second line, the `b` produced by translating `a` remains a `b`. Only the original `b` becomes `x`.

The binary table contains a result for every possible byte. The call deletes the dash and changes the two letters to `bc`. The view still contains the original data. Supplying `None` keeps the surviving bytes unchanged.

For a text literal with character keys use `str::maketrans({"é": "e"})`. Passing `{"é": "e"}` directly to `translate` is a type error. To write the table directly, use `{ord("é"): "e"}`. A key such as `"ab"` in the constructor fails because it contains two scalars.

## Rules

- `str::maketrans(from, to)` and `str::maketrans(from, to, remove)` take strings and return `dict<i32, str>`. The first two strings must have equal numbers of Unicode scalars. Map corresponding characters, then map every character of `remove` to `""`. Repeated keys retain their first insertion position and take the last assigned value.
- `str::maketrans(mapping)` takes a `dict<str, str>`. Each key must contain exactly one Unicode scalar. Convert keys with `ord` and preserve order and complete replacement strings.
- `text.translate(table)` takes a `dict<i32, str>` and returns `str`. For each original scalar in order, append the replacement for its code point if present, otherwise append the original scalar. A replacement can have any number of characters. Keys that cannot occur in the input are harmless. There is no normalization or second pass over replacements.
- `bytes::maketrans(from, to)` and `bytearray::maketrans(from, to)` return a `bytes` table of length 256. Begin with the identity mapping and replace corresponding entries in order. Both inputs must have the same number of bytes. A later entry for the same byte wins.
- `data.translate(table)` and `data.translate(table, delete)` accept a 256-byte table or `None` for an identity mapping. An optional binary `delete` gives the input octets to skip before looking up the remaining octets. Validate the table even for empty input. Binary inputs, tables, deletion lists and constructor arguments can be `bytes`, `bytearray` or `memoryview` in any combination. Read only the visible region of a view. A byte array produces an independent `bytearray`. Bytes and views produce `bytes`.
- Constructors use a type path, including aliases. Both `translate(data, table)` and `data.translate(table)` follow ordinary method and lexical lookup. Evaluate all written operands once in order, then check runtime lengths and perform the translation. Preserve earlier snapshots and respect early exits. These built-ins take positional arguments.
- Apply the 16 MiB scalar limit to the actual translated result in UTF-8 bytes or octets. Inputs can shrink, even to nothing. A table entry that is never used does not consume the result budget. Invalid lengths and oversized results fail on both targets. A binary constructor or translation with scalar constant arguments is also available to constant evaluation.

## Alternatives and costs

Repeated replacement is convenient for a single pattern. A lookup per original element makes swaps and deletions predictable. Text tables use ordinary code points and strings so they can be inspected, edited and passed through existing dictionary APIs. A fixed byte table is compact and can also be constructed directly from host data.

Python accepts several representations of a text replacement. Goolang uses a single value type for the dictionary. Write `chr(n)` to replace a character by code point and `""` to delete it. This keeps custom expansions, typed updates and the dictionary host layout simple.

## Compatibility

No grammar or host layout changes are needed. Existing lexical functions, receiver methods and stored callable fields named `translate` keep their precedence. Text and binary tables have distinct types. Only binary data accepts a separate deletion argument.

## Verification

Run the guide, rejection cases and a complete example on Wasm and all three Python versions. Compare independent results for every octet, repeated keys, non-BMP scalars, combining marks, deletion, expansion, overlapping views and extreme lengths. Check evaluation order, imports, methods, constants, aliasing, host layouts, GC and binary reproducibility.

## Open questions

Other text replacement types and user-supplied lookup callbacks can be considered separately.

## Decision and evidence

Choose ordinary dictionaries and buffers. They work with existing indexing, typed updates, equality, closures and exports on both backends. The [checker](../src/check/text/translation.rs) accepts character-keyed dictionaries at construction and exposes code points for lookup. The [binary translation rules](../runtime/src/translation.rs) are shared with [constant evaluation](../src/resolve/constants/binary.rs).

The [Wasm implementation](../runtime/src/evaluate/text/translation.rs) processes complete Unicode scalars in bounded input blocks. It reuses sorted dictionary positions across calls and builds an index for an unindexed host table. The [CPython emitter](../src/python/emit/translation.rs) translates native constructor results into strings. It checks the final encoded length before native text expansion. A small table can use native occurrence counts. A larger table visits the input once to compute the size. The binary result can only shrink. Rust clients matching every operation should handle `Sequence::TextMap`, `Sequence::ByteMap` and `TextMethod::Translate`.

The [execution tests](../tests/conformance/translation.rs) exercise the guide, swaps, snapshots, aliases and invalid lengths. The [order tests](../tests/order.rs) compare both spellings under imports and source permutations. The [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) host tests use the [same exports](../tests/fixtures/translation.goo) to check GC, native table layouts and exact limits. An independent model compared 3,000 cases covering 684,441 input characters and 1,430,813 octets on five hosts. The [label printer](../examples/labels.goo) uses both types of table.
