# RFC 0054 · Character tests for text and binary data

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Python primitives](0009-python-primitives.md), [text methods](0021-text-methods.md), [case conversion](0032-case-conversion.md), [octet searches](0053-search-patterns.md)

## Problem

A decimal input field, a packet tag and a printable label have different rules. A loop that tests only `"0"` through `"9"` misses decimal digits that `int` accepts. A test for all numbers would also accept fractions the integer parser cannot consume. Protocols that use raw bytes need a predictable ASCII definition.

## Guide

```rust
fn main() {
  let fields = ["42", "４２", "²", "⅓", "茶", ""];
  for s in fields {
    println(s.isdecimal(), s.isdigit(), s.isnumeric());
  }
  println("茶2".isalnum(), "茶2".isalpha(), "茶".encode().isalpha());
  let packet: bytearray = b"GOO 42";
  println(packet.isascii(), memoryview(packet)[4..].isdigit());
  println(isspace("\u{a0}"), b"\xa0".isspace(), " " |> isprintable);
  assert(HEADER && "".isascii() && "".isprintable());
}

const HEADER: bool = b"GOO".isalpha();
```

```text
true true true
true true true
false true true
false false true
false false false
false false false
true false false
true true
true false true
```

Use `isdecimal` to check a run of decimal digits. Signs, separators and spaces require separate handling. Use `isdigit` for the larger set that includes superscript numbers and `isnumeric` for numeric values such as fractions. On raw bytes use `b"42".isdigit()`. The checker rejects `b"42".isdecimal()`. Decode a UTF-8 payload before testing it as text.

## Rules

Each operation has a single receiver and returns `bool`. With the empty-input exceptions below, the receiver must contain at least one element and every element must pass the test.

| Method | On `str` | On `bytes`, `bytearray` or `memoryview` |
| --- | --- | --- |
| `isascii()` | U+0000 through U+007F | 0 through 127 |
| `isspace()` | Unicode whitespace as for `strip()` | Space or 9 through 13 |
| `isalpha()` | Unicode letters, including modifier and other letters | ASCII letters |
| `isdecimal()` | Decimal digits | Unavailable |
| `isdigit()` | Decimal digits and other digits | ASCII digits |
| `isnumeric()` | Decimal digits, other digits and numeric characters | Unavailable |
| `isalnum()` | Each scalar is a letter or a numeric character | ASCII letters and digits |
| `isprintable()` | Unicode letters, marks, numbers, punctuation, symbols or ASCII space | Unavailable |

`isascii` and `isprintable` accept an empty sequence of a supported type. All other tests return `false` for an empty input. Combining marks count separately. For example `"é".isalpha()` is true while `"e\u{301}".isalpha()` is false. Both are printable. No normalization or implicit decoding takes place. ASCII includes control characters. `"\n".isascii()` is true and `"\n".isprintable()` is false.

Use Unicode 16.0. The numeric levels come from [Numeric_Type](https://www.unicode.org/Public/16.0.0/ucd/extracted/DerivedNumericType.txt). Letter and printable status use [General_Category](https://www.unicode.org/reports/tr44/#General_Category_Values). Text whitespace includes U+001C through U+001F and the Unicode White_Space property. Binary classification never consults a locale.

Evaluate the receiver exactly once. Support ordinary calls, pipes and methods. A visible function declaration keeps precedence. Scalar expressions in constants use the same rules. No method changes a collection, buffer or view.

## Alternatives and costs

A predicate passed to `all` can combine several rules but accepts empty data and needs an explicit way to classify each element. These methods use Python's [string tests](https://docs.python.org/3.14/library/stdtypes.html#str.isalpha), [numeric tests](https://docs.python.org/3.14/library/stdtypes.html#str.isnumeric) and [byte tests](https://docs.python.org/3.14/library/stdtypes.html#bytes.isalpha). A single Unicode version makes programs reproducible across targets. The cost is additional character data for Wasm and for CPython versions with earlier Unicode databases.

## Compatibility

The new spellings are ordinary built-in names. Existing declarations and package lookup keep their meaning. There are no new keywords, host signatures or external Wasm imports. CPython 3.14 uses Unicode 16.0. CPython 3.12 and 3.13 need the same character sets as the compiler for properties that differ between versions. Binary methods use ASCII on all three.

## Verification

Execute the guide. Compare every scalar and every byte with an independent Unicode 16.0 reference across both targets, plus empty inputs, mixed sequences, combining characters, the boundaries of new assignments and sliced views. Check constant folding, missing or extra arguments, invalid receiver types, package order and user declarations. Confirm that the compiler and generated programs work offline and that unrelated Wasm programs do not pay for the classification tables.

## Decision and evidence

Keep the three numeric predicates separate so a program can choose exactly which inputs it accepts. The [shared implementation](../runtime/src/character.rs) uses a [local copy of Unicode numeric data](../runtime/data/README.md) and the pinned general categories. [Wasm](../runtime/src/evaluate/text/input.rs) reads bounded blocks on scalar boundaries. Views use checked owner-relative offsets. [CPython](../src/python/emit/character.rs) uses native methods when their definitions match and compiles character classes for the remaining tests. A byte pattern matches a contiguous view directly.

The [conformance suite](../tests/conformance/character_tests.rs) covers the guide, combining characters, scalar boundaries, empty sequences and name lookup. [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) exercise the same [exported functions](../tests/fixtures/character_tests.goo) for every scalar and every octet. Their reference digest packs the results of the eight native CPython 3.14 methods in the order shown in the fixture. The [spreadsheet example](../examples/columns.goo) uses `isalpha` to validate an ASCII column label.
