# RFC 0051 · Splitting lines and extracting fields

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Text and binary sequences](0021-text-methods.md), [buffers](0011-ranges-and-buffers.md), [destructuring](0015-destructuring.md)

## Problem

Reading records often starts with separating lines, keeping the first delimiter or taking a suffix from the right. With `split` alone a program has to check field counts, reassemble the left part of a record or handle different newline conventions by hand. A fixed triple also makes a missing separator distinguishable from an empty payload.

## Guide

```rust
fn main() {
  let text = "fruit:ripe:pear\r\ntea:green\n";
  for line in text.splitlines() {
    let (tag, sep, value) = line.partition(":");
    if sep != "" { println(tag, value); }
  }
  let (name, _, suffix) = "report.2026.csv".rpartition(".");
  println(name, suffix);
  println("east / west / north".rsplit(" / ", 1));
  println("  a  b  c ".rsplit(None, 1));
  let record: bytearray = b"name=\xff";
  let (key, mark, data) = record.partition(b"=");
  println(key, mark, data.hex());
  println(b"a\r\nb\n".splitlines(true));
}
```

```text
fruit ripe:pear
tea green
report.2026 csv
["east / west", "north"]
["  a  b", "c"]
bytearray(b'name') bytearray(b'=') ff
[b'a\r\n', b'b\n']
```

A binary record uses binary separators. Write `record.partition(b"=")`. The expression `record.partition("=")` fails to type check.

## Rules

Evaluate the receiver, then arguments once each in source order. Keep the existing name resolution rules for methods, direct calls and pipes. For example `path.rsplit("/", 1)`, `rsplit(path, "/", 1)` and `path |> rsplit("/", 1)` give the same result in the absence of a user declaration.

The field type `F` is `str` for text, `bytearray` for byte arrays and `bytes` for both bytes and views. Text requires text separators. The three binary forms can be mixed. Every field, including the separator in a successful partition, is a snapshot of type `F`.

| Call | Result | Meaning |
| --- | --- | --- |
| `s.rsplit(sep, n)` | `[F]` | Choose up to `n` cuts from the right and return the fields in source order |
| `s.splitlines(keep)` | `[F]` | Split at line boundaries. The optional `bool` keeps the original endings when true |
| `s.partition(sep)` | `(F, F, F)` | Return the parts before, at and after the first match |
| `s.rpartition(sep)` | `(F, F, F)` | Return the same parts for the last match |

For `rsplit` use the existing `split` defaults. Missing or `None` separators select whitespace. A missing or negative `i32` limit permits all cuts. Explicit separators select whole non-overlapping occurrences from the right, including when all cuts are allowed. For instance `"aaaaa".rsplit("aa")` gives `["a", "", ""]`. Preserve empty fields. In whitespace mode skip trailing runs and keep the untouched prefix once the limit is reached. With zero cuts `"  a   b  ".rsplit(None, 0)` yields `["  a   b"]`. Whitespace alone always yields `[]` in this mode.

`splitlines()` drops the endings. An empty input gives `[]`. A final ending adds no extra line. Every boundary closes a line, including a blank one. Both text and binary recognize LF, CR and the pair CRLF as a single ending each. Text also recognizes vertical tab, form feed, U+001C through U+001E, U+0085, U+2028 and U+2029. Keep the exact original ending with `splitlines(true)`. This includes both elements of CRLF together.

If a separator is absent, `partition` returns the whole input in the first position and `rpartition` in the last. The two other fields are empty. An empty separator fails at runtime in both partition methods and in `rsplit`, even with zero cuts. The existing limit of 1,048,576 fields applies to each split, including `splitlines`.

## Alternatives and costs

A list from `split(sep, 1)` is useful for iteration. A triple gives a fixed shape for destructuring and preserves the delimiter. These rules follow [Python's right split](https://docs.python.org/3.14/library/stdtypes.html#str.rsplit), [text line boundaries](https://docs.python.org/3.14/library/stdtypes.html#str.splitlines) and [binary line boundaries](https://docs.python.org/3.14/library/stdtypes.html#bytes.splitlines). A Python binary partition can retain a separator of another binary type. Consistent field types let Goolang callers rely on the receiver alone.

## Compatibility

There are no new keywords or host layouts. The Wasm collector must retain each field through its enclosing list or tuple. CPython can call native methods after conversion of binary arguments and a size check for large line inputs.

## Verification

Run the guide, check all line boundaries, rightmost overlaps, missing and empty fields, mixed binary arguments, view snapshots, call order and errors. Compare both targets with a native reference and exercise field limits, host collection, type inference and reordered packages.

## Decision and evidence

Use the receiver to type all fields. An explicit separator in a partition makes missing delimiters easy to handle in ordinary control flow, as in [records.goo](../examples/records.goo). The [checker](../src/check/text.rs) shares result types with inference. The [Wasm evaluator](../runtime/src/evaluate/text.rs) scans in the requested direction and registers each batch of fields with its parent. The [CPython emitter](../src/python/emit/limits.rs) links one shared check per line format used in the program. Only inputs longer than the field limit need a separate count.

The [conformance tests](../tests/conformance/splitting.rs) execute the guide, check the exact line limit and reject empty separators and excess fields. [Host tests](../tests/python.rs) cover mixed inputs and released views. [Wasm tests](../tests/wasm.rs) keep 6,000 triples alive through collection and release the batch. The [package tests](../tests/order.rs) cover shuffled declarations and [an imported alias](../tests/cli/dependencies.rs) can take precedence over a method even when the imported function internally calls the built-in.
