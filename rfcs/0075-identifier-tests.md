# RFC 0075 · Unicode identifier checks on strings

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Character tests](0054-character-tests.md), [Python primitives](../docs/primitives.md)

## Problem

When a program imports a table of named columns, allowing only letters rejects useful names such as `station_2`. Testing every character with `isalnum` would accept a leading digit and reject combining marks. An identifier has different rules for its first character and the rest.

## Guide

```rust
fn main() {
  let names = ["", "class", "_", "part_2", "2nd", "名", "e\u{301}", "two words"];
  println([name for name in names if name.isidentifier()]);
  println(isidentifier("x9"), "\u{301}x" |> isidentifier);
}
```

```text
["class", "_", "part_2", "名", "é"]
true false
```

A combining mark can follow a letter. Here the last test puts that mark first and returns `false`. The word `class` passes the spelling check. A program that generates code can apply a separate keyword check for its target language.

Calling `b"tag".isidentifier()` is a type error. Decode a UTF-8 byte string before testing it.

## Rules

- Provide `s.isidentifier()`, `isidentifier(s)` and `s |> isidentifier`. Accept exactly one `str`, evaluate it once and return `bool`. Support ordinary call resolution and scalar constant expressions.
- The string must be nonempty. The first Unicode scalar must be an underscore or have the Unicode 16.0 `XID_Start` property. Each remaining scalar must have the `XID_Continue` property. A digit may follow the first character. An internal UTF-8 block boundary has no effect on these positions.
- Use the input as supplied. The check performs no normalization, trimming, case folding, spelling changes or keyword lookup. Reserved words can satisfy these character rules.
- Keep the source lexer independent. Its Unicode identifier tables may advance with the compiler dependency. This text operation uses the same fixed Unicode release as the other string predicates. It does not predict whether a name can be declared in a particular scope.

## Alternatives and costs

[Python's identifier predicate](https://docs.python.org/3/library/stdtypes.html#str.isidentifier) separates valid spelling from keyword checks. Its [lexical rules](https://docs.python.org/3/reference/lexical_analysis.html#identifiers) distinguish initial characters from subsequent ones. Delegating entirely to the host would use different Unicode versions on the supported interpreters. An ASCII-only test would exclude names from many languages.

Store the two properties in the existing table of character flags. The Wasm scanner can carry its existing nonempty state between blocks. Earlier CPython targets can match two generated character classes, compiling them once when the predicate is used.

## Compatibility

The built-in follows existing character methods and leaves locally defined callables and package functions in scope. Source identifiers, package resolution, normalization, the binary buffer interface and the set of host imports stay unchanged.

## Verification

Compare each Unicode scalar in both positions against CPython 3.14. Check empty strings, keywords, underscores, digits, combining marks, supplementary characters and invalid separators. Exercise a multibyte boundary across scanner blocks, very long inputs, constant folding, short-circuiting, declaration order and type errors. Run the guide and example on all supported hosts and reproduce their artifacts.

## Decision and evidence

The [shared character scanner](../runtime/src/character.rs) keeps track of the first scalar across UTF-8 blocks. Two flags fit alongside the existing properties in each 32-bit table entry. The [CPython emitter](../src/python/emit/character.rs) uses a native call on 3.14 and a full match with generated Unicode 16.0 classes on 3.12 and 3.13.

The [host fixture](../tests/fixtures/identifiers.goo) checks all 1,112,064 Unicode scalars in each position. Comparing with CPython 3.14 gave 141,247 valid first characters and 144,522 valid continuations. [Conformance tests](../tests/conformance/identifiers.rs) cover the guide, call resolution, constants and strings crossing multiple blocks. The [headers example](../examples/headers.goo) uses the predicate after cleaning column labels.
