# RFC 0021 · Text and binary sequence methods

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Scalar types](0009_python_primitives.md), [buffers](0011_ranges_and_buffers.md), [resource limits](0012_scalar_expansion.md) and [byte literals](0014_contextual_byte_literals.md).

[RFC 0100](0100_iterable_join.md) extends the original `join` rule below to typed iterables and mixed binary chunks.

## Problem

Reading a delimited record currently requires a loop over individual characters. Even a simple search needs care to report the correct index after a multibyte character. Binary records need the same operations without requiring valid UTF-8.

## Guide

```rust
fn main() {
  let row = "  茶,pear,,茶  ".strip();
  let fields = row.split(",");
  println(row.find("pear"), row.count("茶"), fields.len());
  println(" / ".join(fields).replace("pear", "梨"));
  println("  first\tsecond   third ".split(None, 1));
  let packet: bytearray = b"key=\x00\xff";
  let parts = packet.split(b"=", 1);
  println(parts[0].decode(), parts[1].hex());
}
```

```text
2 2 4
茶 / 梨 /  / 茶
["first", "second   third "]
key 00ff
```

`b"left|right".split("|")` mixes octets with text. Write `.split(b"|")` or decode the whole record first.

## Rules

Use the ordinary built-in calling forms. `find(s, part)` and `s.find(part)` are equivalent. Visible package functions keep precedence. Evaluate the receiver and all arguments once, from left to right.

For a `str` receiver each pattern, separator, replacement or strip set is a `str`. A binary receiver (`bytes`, `bytearray` or `memoryview`) accepts any of the three binary types as those arguments. Sequence results have the receiver type, except that operations on views produce `bytes`. No operation changes its inputs. Text positions count Unicode scalar values and binary positions count octets.

| Call | Result |
| --- | --- |
| `s.startswith(p)`, `s.endswith(p)` | `bool` for a complete prefix or suffix match |
| `s.find(p)`, `s.rfind(p)` | `i32` first or last start index, or `-1` if absent |
| `s.count(p)` | `i32` number of non-overlapping occurrences, scanning left to right |
| `s.replace(old, new)` | Replace those occurrences without rescanning inserted data |
| `s.removeprefix(p)`, `s.removesuffix(p)` | Drop exactly one matching prefix or suffix, preserving the input on a miss |
| `s.strip()`, `s.lstrip()`, `s.rstrip()` | Trim whitespace at both ends, the start or the end respectively |
| `s.strip(chars)`, `s.lstrip(chars)`, `s.rstrip(chars)` | Trim runs of elements belonging to the given set |
| `s.split(sep, maxsplit)` | List of fields. Both arguments are optional |
| `sep.join(parts)` | Interleave the separator between successive elements of a homogeneous list |

The empty search pattern occurs at every boundary, including both ends. Empty strip sets and empty prefixes and suffixes remove nothing.

An explicit separator matches whole non-overlapping substrings and preserves empty fields, including at both ends. An empty separator fails at runtime. With no separator or `None`, skip initial whitespace, combine runs and omit empty fields. Binary whitespace consists of 9 through 13 and 32. Text whitespace uses the Unicode White_Space property plus U+001C through U+001F. An `i32` split limit counts cuts. Negative limits allow all cuts. At the limit preserve the entire remainder, skipping the whitespace run before it in whitespace mode. In particular `"  a  b ".split(None, 0)` yields `["a  b "]`.

Split fields have the sequence result type. Join accepts a list of strings for text, or a list of one binary type for a binary separator. An empty literal list is inferred from the separator. Empty lists produce an empty sequence. The existing 16 MiB scalar limit applies to growth in replacement and joining, measured in UTF-8 bytes for text. Split produces at most 1,048,576 fields to bound allocation of small objects. Exceeding either limit fails on both targets.

## Alternatives and costs

Library functions over slices could implement part of this API. A common set of typed methods allows efficient substring search, one allocation per field and native CPython methods. Typed checks and limits add work to both emitters. An explicit encoding boundary avoids guessing how to interpret a binary separator.

## Compatibility

No new keywords, type syntax, host layouts or imports. Direct and dot calls follow the existing name resolution rules. Existing byte literal defaults remain in force.

## Verification

Run the guide and compare both targets for repeated, missing, empty and multibyte patterns, overlapping matches, embedded zeroes, uneven whitespace, bounded splitting, empty lists, typed buffers and side effects. Check rejections for mixed text and bytes, invalid limits and argument counts. Exercise resource failures, collection of split lists, host types and reordered package files.

## Open questions

Search bounds, reverse splitting, limited replacement and Unicode case conversion can be specified separately.

## Decision and evidence

Implemented following local prototype review. Separate methods distinguish a strip set from a complete prefix or suffix. [Shared type and size checks](../src/check/text.rs) feed native CPython calls and the [Wasm evaluator](../runtime/src/evaluate/text.rs). The [execution suite](../tests/conformance/text.rs) checks this guide and 2,600 paired results. [Wasm tests](../tests/wasm.rs) verify that retaining and releasing a split list controls the lifetime of its fields. [CPython tests](../tests/python.rs) check native return types and independent buffers. Try [records.goo](../examples/records.goo) for an example with a binary payload.
