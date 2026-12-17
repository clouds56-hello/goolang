# RFC 0022 · String interpolation

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Package compilation](0001-package-compilation.md), [scalar constants](0006-public-constants.md), [collection display](0013-collection-display.md) and [text methods](0021-text-methods.md).

## Problem

Combining values with literal punctuation currently requires repeated `+` and `str` calls. A message such as `"row " + str(i) + " has " + str(n) + " fields"` becomes hard to scan and can copy earlier parts repeatedly.

## Guide

```rust
const TITLE: str = f"{APP} {{v{MAJOR}}}";

fn main() {
  let tags = "tea,梨".split(",");
  let first = tags[0];
  println(f"{TITLE} has {tags.len()} tags");
  println(f"first={first!r}, all={tags}");
  println(f"{if tags.len() > 1 { "many" } else { "one" }}");
}

const APP: str = "store";
const MAJOR: i32 = 2;
```

```text
store {v2} has 2 tags
first="tea", all=["tea", "梨"]
many
```

`f"empty {}"` has no expression to evaluate. Use `f"empty {{}}"` to print the two braces or place an expression inside them.

## Rules

- An `f` immediately followed by a double quote begins an interpolated `str`. Other uses of the identifier `f` are unchanged. Plain and byte strings retain their existing meaning.
- Literal text accepts the usual string escapes. Within literal text, `{{` and `}}` emit one brace each. A Unicode escape such as `\u{7b}` also produces literal text.
- A single opening brace starts a field. Parse one ordinary expression, an optional `!r`, and a closing brace. Normal lexical rules apply inside a field, including comments, quotes, nested interpolations, blocks and dictionary literals. An expression beginning with a brace needs a space or parentheses after the opening delimiter to distinguish it from a literal brace.
- Each field is evaluated and displayed once, left to right. Default display follows `str(value)`. The `!r` form follows `repr(value)`, including quotes and escapes for strings. These conversions are intrinsic and retain their meaning when a local binding shadows a built-in.
- Evaluate fields in the surrounding scope. An early return or failed `?` skips subsequent fields. An interpolation that completes produces `str`. A field that always exits makes the entire expression diverge. Non-displayable types are diagnosed at the offending field.
- A scalar constant can use an interpolation if each field is itself a valid scalar constant expression. References inside fields participate in the ordinary dependency order and cycle checks. A computed string is never a pattern.
- Report unmatched braces, empty fields, unsupported conversions and invalid field expressions at their source locations. The parser's expression nesting limit also applies inside interpolation.
- Limit the total UTF-8 result to 16 MiB, including literal parts. Fail when a part would cross that boundary. Constant overflow is a compile-time error. Runtime overflow fails the invocation. Both targets accumulate checked parts and join once.

## Alternatives and costs

A format function with positional placeholders would separate values from their uses. Interpolation keeps them adjacent and permits full type checking at the original source locations. It adds lexer state for nested fields. The explicit prefix leaves ordinary strings containing JSON, templates and braces unchanged. Quoted display reuses the existing representation of collection elements.

## Compatibility

No keyword, external runtime dependency, host ABI or package format changes. Programs using `f` as a function or variable continue to compile. Explicit conversions such as `value.hex()` work inside fields.

## Verification

Execute the guide, compare nested text and collection display across both targets and check observable side effects, captures and early exits. Exercise empty strings, escaped braces, nested quotes, malformed fields, long sequences of fields, expression depth, constant cycles, cross-file ordering and size limits. Compare artifacts from independent builds.

## Open questions

[RFC 0077](0077-field-formats.md) adds text and integer presentations, alignment, text precision and `!s`. [RFC 0108](0108-ascii-display.md) adds `!a` for ASCII representations. [RFC 0109](0109-interpolation-labels.md) adds expression labels with `=`.

## Decision and evidence

Implemented using the [ordinary lexer](../src/lexer.rs) and [expression parser](../src/parser.rs). Fields share the existing [display rules](../src/check/display.rs) and [scalar constant evaluation](../src/resolve/constants.rs). [Conformance tests](../tests/conformance/interpolation.rs) cover the guide, escapes, nesting, early exits and size limits. [Diagnostics](../tests/check.rs) check malformed fields at their original file locations. [Package tests](../tests/cli/dependencies.rs) exercise imported constants and function calls. The [invoice example](../examples/invoice/src/main.goo) uses interpolation in a loop and in its final total.
