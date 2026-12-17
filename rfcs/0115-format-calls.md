# RFC 0115 · Checked format calls

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Scalar constants](0006-public-constants.md), [Interpolation](0022-interpolation.md), [Text and integer fields](0077-field-formats.md), [Real fields](0078-real-formats.md), [Complex fields](0079-complex-formats.md), [Uniform calls](0083-uniform-calls.md), [Prelude callbacks](0111-prelude-callbacks.md)

## Problem

A timetable prints the hour and minute with the same two-digit format. A ticketing package can have several files that print the same identifier. Repeating `02d` or `#06x` in each field makes it easy for one place to drift. An ordinary call can use a shared specification while keeping the value and the presentation visible together.

## Guide

```rust
const HEX: str = "#06x";
fn main() {
  let tag = 42;
  println(format(tag, HEX), tag.format(HEX));
  println(format("雪山", "·^6"), 0.125.format(".1%"));
  println([3, 7].map(format));
}
```

```text
0x002a 0x002a
··雪山·· 12.5%
["3", "7"]
```

`format(tag, HEX)` uses the same options as `f"{tag:#06x}"`. The dot spelling passes `tag` as the first argument. The two dots on each side of `雪山` center a two-scalar name in six positions. The last line uses the one-argument function as a callback. For a specific presentation write `[3, 7].map(n => n.format("02d"))`.

Use a string literal or a named string constant for the specification. Define `const RATE: str = ".1%";` and then write `format(rate, RATE)`. If the program must choose between two presentations, use `if brief { rate.format(".0%") } else { rate.format(RATE) }`.

## Rules

- Add `format` to the prelude. It takes one or two arguments and returns `str`. Use ordinary scope and receiver priority. A method `format(self)` on the first argument wins in both spellings. An explicit dot can call a field. Local bindings, visible declarations and imports keep priority over the prelude. Interpolation keeps its own display rules even in a scope that defines `format`.
- `format(x)` and `format(x, "")` perform the same display conversion as the built-in `str(x)`. Structured values keep their usual quoting and order. A typed callback such as `let show: (i32) => str = format;` selects the one-argument form. A bare name has no receiver. To select a method on each item use `cards.map(c => c.format())`.
- For a second argument accept an ordinary string literal or the name of a visible `str` constant. Apply the same rule to a qualified name or an import alias. Resolve constants in dependency order. A local shadows the constant of the same name. An unresolved name receives the usual constant lookup diagnostic and an import suggestion when available. Reject a local, parameter or other expression as the specification. A constant initializer may compute the text using the existing scalar constant rules. A two-argument callback would require a runtime specification. Use a lambda that names a checked specification instead.
- Interpret a nonempty specification as the part after the colon in a field. Use the decoded content of the string. A brace or colon can be an ordinary fill character. Use the field grammar and type rules for `str`, `i32`, `int`, `float` and `complex`. For example, `format(3, ".2d")` is invalid because decimal integer presentation disallows precision. For other displayable values, use `format(str(value), ">10")`. A conversion such as `!r` belongs to an interpolated field. A call can use `format(repr(value), ">10")`.
- The input string in `format("{}", spec)` is a value to display. There is no replacement-field expansion inside that value. Use a formatted string literal for a sentence containing several expressions.
- Evaluate the value once. The specification has no runtime evaluation. Validate the grammar even along a skipped path, and check compatibility whenever the value has a type. Only a reached expression performs a value-dependent conversion. For example, an invalid code point for `c` fails at runtime or in a live constant. Retain existing limits on field width, precision, byte size and numeric conversion.
- Emit the same checked field operation as for interpolation. Wasm receives the resolved options with the value. CPython bytecode uses the existing output checks and native field formatting. Default display uses the ordinary conversion on either backend. Keep both public host interfaces unchanged.

## Alternatives and costs

Passing a format string at runtime would allow a single function to accept user-defined presentations. It would require checking the grammar, type compatibility and resource bounds on both targets at runtime. A named constant gives programs a way to share a presentation with the same compile-time diagnostics and cost as a field. Building a string with several replacement fields already has syntax and evaluation rules in [RFC 0022](0022-interpolation.md).

## Compatibility

Previously unresolved uses of `format` may now resolve to the prelude. Existing user functions, methods, fields, imported names and interpolated strings keep their meaning. A function from another file still needs qualification or an import to be visible. No file or declaration order changes the choice of presentation.

## Verification

Run the guide and a timetable example. Compare default display, constants, explicit conversions, aliases and typed callbacks with interpolated fields. Exercise early exits, shadowed names, unknown constants, bad syntax, skipped conversions, size limits and Unicode boundary cases. Check scalar results on every host against independent expected strings. Reorder modules and declarations and compare generated binaries and error spans. Repeat full verification from a clean checkout.

## Open questions

Runtime specifications would need a common grammar and allocation checks, including decisions about invalid input and error reporting. This proposal keeps the second argument static.

## Decision and evidence

Adopt an ordinary prelude function with a checked specification. Literal and named formats generate the same code. Even a short constant expression can construct a long specification. Parse its grammar once per declaration and resolve the presentation separately at each use so one width can align text and numbers differently. The [timetable](../examples/timetable.goo) supplies the same `02d` to an ordinary call and a dot call. The [execution tests](../tests/conformance/format_calls.rs) distinguish direct method calls from callback references. The [module tests](../tests/cli/modules.rs) cover a missing import, block aliases and user functions named `format`. The [order tests](../tests/order.rs) compare both spellings and both kinds of specification.

The prototype compared 11,880 specifications with Python's built-in formatter over 1,173,940 inputs and presentations per host. All five hosts matched. The [host fixture](../tests/fixtures/format_calls.goo) runs the same boundary checks as interpolation on Wasm and CPython. The [compiler tests](../tests/check.rs) check precise error locations, skipped constants and the absence of a temporary list for a single field.
