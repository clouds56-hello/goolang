# RFC 0109 · Expression labels in interpolation

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Interpolation](0022-interpolation.md), [Field formats](0077-field-formats.md), [Uniform calls](0083-uniform-calls.md), [ASCII representations](0108-ascii-display.md)

## Problem

A programmer tracing a calculation writes `f"fares.sum()={fares.sum()}"`. Editing only the calculation leaves a misleading label. Copying a longer expression into a string also requires escaping quotes and braces. The label should follow the expression even when that expression calls a function with side effects.

## Guide

```rust
const HEADER: str = f"{ROUTE=}";

fn main() {
  let name = "café";
  let fares = [3, 5, 7];
  println(HEADER);
  println(f"{name=} {name = !s} {name=!a}");
  println(f"{fares.sum() = :04d} {fares.len() == 3=}");
}

const ROUTE: str = "blue";
```

```text
ROUTE="blue"
name="café" name = café name="caf\xe9"
fares.sum() = 0015 fares.len() == 3=true
```

Put `=` immediately after an expression to print the expression and its value. Write spaces around `=` when you want the spaces in the output. By default, a string appears in quotes. Use `!s` for plain text or `!a` to escape non-ASCII characters in the value. A format like `:04d` pads just the number.

The expression is evaluated once. In `f"{read()=}"`, the label `read()=` comes from the source file. Avoid including sensitive literals or comments in a field that will appear in a log. A hand-written label such as `f"fare={fares.sum()}"` is useful for a stable user-facing message.

A single `=` cannot compare two numbers. Use `f"{total == limit=}"` to show a comparison or `f"{total=}"` to inspect just the total.

## Rules

- After a complete field expression, allow a single `=` before its optional conversion and format specification. The marker has no effect on expression parsing. Comparisons, `=>`, assignments within blocks, patterns, named arguments and sign-aware alignment keep their current grammar. Escaped braces in the surrounding text remain literal.
- Copy the exact UTF-8 source after the opening brace through the marker and any following whitespace and comments. Stop at the conversion marker, colon or closing brace. Preserve spelling, line breaks, comments, escapes, punctuation and nested interpolations in this copy. Never interpret the copied text as another expression or string literal.
- For a labelled field with neither a conversion nor a colon, use `!r`. A conversion (`!s`, `!r` or `!a`) or a colon selects the same behavior as in an ordinary field. For example, `f"{name=:}"` displays plain text. Both conversion and formatting apply only to the value. A non-ASCII identifier stays visible in the label even with `!a`.
- Treat the label as an ordinary literal part immediately before the value. Preserve scope, order, short-circuiting, early exits and constant dependency checks. Evaluate each expression once. Apply the 16 MiB UTF-8 result budget to the label and value in sequence. If a label exceeds the remaining budget, fail before evaluating the following expression.
- Reject a missing expression, an extra operand after the marker, or a conversion in the wrong position. Retain the original file and byte offsets for expressions, conversions and specifications.

## Alternatives and costs

A library function can attach a user-supplied label but cannot inspect the spelling of an argument. Printing the parsed tree would discard spelling, spacing and comments. Copying the source is simple and predictable, at the cost of embedding the chosen text in the output program. Each label consumes space proportional to the source it reproduces. The existing nesting limit also covers nested labels.

## Compatibility

Existing valid fields keep their behavior. Inputs such as `f"{value=}"` previously produced a parse diagnostic. The parser can represent a label as a literal `FormatPart` followed by the ordinary value part. No new public syntax variant, bytecode instruction or Wasm host function is required.

## Verification

Run the guide and a complete example on both targets. Check exact source text, multibyte identifiers, CRLF, nested braces, skipped and returning expressions, every conversion, an empty format, width, precision and numeric presentations. Test constants, module imports, uniform calls and reordered files. Compare diagnostics at their original spans. Stress long adjacent fields, the nesting limit and combined output at the size boundary.

## Decision and evidence

The [parser](../src/parser.rs) preserves the source slice and supplies `!r` only for a bare label. This approach keeps the usual formatting and control flow on both targets. It also makes the label part of the output in every build. A separate switch to remove labels would change the meaning of the program.

The [turnstile example](../examples/turnstile.goo) and [conformance tests](../tests/conformance/interpolation_labels.rs) cover calculations, constants, field conversions, source whitespace and comments, early exits and size limits. [Diagnostics](../tests/check.rs) retain the original spans. [Module tests](../tests/cli/modules.rs) exercise lexical imports and receiver priority. [Order tests](../tests/order.rs) compare application and test artifacts across declaration orders and explicit prefixes.
