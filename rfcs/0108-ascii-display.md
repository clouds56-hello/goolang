# RFC 0108 · ASCII representations

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Scalar constants](0006-public-constants.md), [Expansion limits](0012-scalar-expansion.md), [Collection display](0013-collection-display.md), [Interpolation](0022-interpolation.md), [Structured display](0025-data-display.md), [Field formats](0077-field-formats.md), [Uniform calls](0083-uniform-calls.md)

## Problem

A diagnostic may need to travel through a channel limited to ASCII. `repr("café")` adds quotes and leaves the accent visible. `"café".isascii()` detects the problem but gives the reader no way to see the original characters. A programmer should be able to escape a string or a complete record without writing a traversal for every type.

## Guide

```rust
const HEADER: str = f"next={DESTINATION!a}";

fn main() {
  let code = "café";
  println(HEADER);
  println(ascii(code), "東京".ascii());
  println(f"|{code!a:>12s}|");
  println(f"{[code, DESTINATION]!a}");
}

const DESTINATION: str = "月🌙";
```

```text
next="\u6708\U0001f319"
"caf\xe9" "\u6771\u4eac"
|   "caf\xe9"|
["caf\xe9", "\u6708\U0001f319"]
```

The conversion quotes strings, then escapes the non-ASCII characters. The converted spelling of `"café"` occupies nine positions, including the two quotes. Aligning it to the right in a field of twelve adds three spaces. A list keeps its usual punctuation.

Use `f"{n!a:>8}"` to right-align converted text. A numeric format such as `f"{n!a:08x}"` fails because the conversion has already produced a string. Write `f"{n:08x}"` for padded hexadecimal digits.

## Rules

- Add a prelude function `ascii(value) -> str` and its uniform spelling `value.ascii()`. Accept exactly one value of any type supported by `repr`. Follow normal lexical lookup and receiver priority. The identifier `ascii` remains available to users.
- Allow `!a` after an interpolated expression wherever `!r` or `!s` is allowed. It invokes the intrinsic ASCII conversion even when a method, local or import shadows the prelude function. Check, evaluate and display the field once in its original position. Preserve early exits.
- First form the Goolang representation of the value, including its usual quotes and escapes. Leave the ASCII characters in that representation alone. For each remaining Unicode scalar, emit a backslash followed by `x` and two lowercase hexadecimal digits through U+00FF, `u` and four digits through U+FFFF, or `U` and eight digits for larger values. Pad with zeroes. Handle a supplementary scalar as one value. For example, `🌙` gives `\U0001f319`.
- Apply the rule to the complete representation. Existing ASCII escapes for quotes, backslashes, controls and line separators are already final. A byte buffer keeps its byte escapes. A string within a collection receives exactly one pair of quotes. Preserve the display order of dictionaries, sets and fields.
- Apply text formatting to the converted field. Precision may cut inside an escape. Width counts converted characters. A non-ASCII fill or surrounding literal can still introduce non-ASCII text to the whole interpolation.
- Use the same rules for scalar constants, Wasm and CPython. Keep the usual 16 MiB check on the representation and on its ASCII result, before any precision truncation. A live overflow fails a constant at compile time or a dynamic expression at runtime. An unselected expression still undergoes type checking.

## Alternatives and costs

Changing `repr` would make ordinary messages with names and multilingual text harder to read. Escaping during every recursive display operation would duplicate work and could double the backslashes of an existing escape. Converting the finished representation lets every type share the same display implementation. It can require one additional string. Bound the result and keep ordinary display unchanged.

## Compatibility

There is no new keyword, host import or package format. A previously unresolved call named `ascii` may now resolve to the prelude. An explicit import or a qualified name still selects a user declaration. Rust clients that match all `syntax::FieldConversion` variants will need a case for `Ascii`. Rust clients that match every `goo_runtime::Operation` will need a case for `EscapeAscii`. The escaped form is for displaying data. Goo source continues to use its own Unicode literal syntax.

## Verification

Compare both call forms and interpolation on constant and computed values. Include every escape width, nested containers, records, enums, Unicode controls and text precision. Compare all representable Unicode scalars on both targets, check boundary sizes, and exercise lexical shadowing and receiver priority in a separate module. Verify the emitted application and test programs with declarations and files reordered. Run all examples on Wasm and CPython.

## Decision and evidence

Use the ordinary Goo representation so nested data, strings and existing escapes retain their spelling on each target. The [field log](../examples/field_log.goo) demonstrates how a note with a line break or a supplementary character fits on one ASCII line. Reading these spellings back from a file and adding more string-literal escapes remain separate design choices.

[Conformance tests](../tests/conformance/ascii_display.rs) exercise the guide, nested data, width and precision, and control flow. The display functions, `print` and `println` propagate an argument that always exits. Earlier versions rejected some of these expressions with `cannot display !`. [Negative tests](../tests/check.rs) check unsupported inputs, skipped expressions and oversized constants. [Module tests](../tests/cli/modules.rs) cover lexical scope, and [order tests](../tests/order.rs) compare reordered builds. [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) tests check every Unicode scalar, retained results after collection and the 16 MiB boundary.
