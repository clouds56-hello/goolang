# RFC 0013 · Displaying built-in collections

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Scalars](0009_python_primitives.md), [collections](0010_keyed_collections.md), [binary views](0011_ranges_and_buffers.md)

## Problem

`println(scores["amy"])` works, yet inspecting the whole dictionary requires a loop. Passing containers directly to Python's formatter would introduce differences in set order, boolean spelling and view addresses.

## Guide

```rust
fn main() {
  let scores: dict<str, int | None> = {"amy": 8, "lee": None};
  println(scores, scores.items());
  println({"z", "a"}, range(3, -1, -1));
  println("label", repr("two\nlines"), [true, false]);
}
```

The output is

```text
{"amy": 8, "lee": None} [("amy", 8), ("lee", None)]
{"a", "z"} range(3, -1, -1)
label "two\nlines" [true, false]
```

`println((x: i32) => x)` has no display form. Choose the result of a call or print particular fields of a user-defined value.

## Rules

- `str`, `print` and `println` accept built-in scalar and sequence values, dictionaries, sets, tuples, unit and unions whose members support display. Each argument evaluates once and arguments retain source order. This RFC left user-defined structs, enums, functions and unconstrained type parameters to explicit formatting. [RFC 0025](0025_data_display.md) later added structural display for records and enum values.
- `repr(x)` renders the nested form of a value. A top-level string prints as plain text. Quote nested strings with double quotes and escape double quotes, backslashes, controls and line separators. Keep the spelling of all other scalar values, including lowercase booleans.
- Separate entries with a comma and a space. Use `[a, b]` for a list, `(a, b)` for a tuple, and `{k: v}` for a dictionary in insertion order. Show sets in ascending order, using `set()` when empty. Keep a trailing comma on singleton tuples and singleton sets. Wrap a nonempty frozen set in `frozenset(...)` and use `frozenset()` when empty.
- Display a range as `range(start, stop, step)` and omit the step when it is one. Display `memoryview` with the visible bytes inside `memoryview(...)`. Never show addresses.
- Count the UTF-8 bytes of the rendered entries and their separators as they are produced. Fail if these exceed the [16 MiB scalar limit](0012_scalar_expansion.md), even when entries refer to the same value.
- This is a human-readable display format. It makes no serialization guarantee.

## Alternatives and costs

A host formatter would need dynamic type information that the Wasm backend erases. Instead, lower the statically known structure into ordinary loops. Join the rendered elements in one pass over the text to avoid repeatedly copying a growing prefix. Temporary strings and lists remain live until the join finishes.

## Compatibility

Existing scalar display remains unchanged. The new `repr` built-in follows ordinary name lookup. A package function may shadow it.

## Verification

Run the guide, check escaping, empty and singleton containers, nested unions, non-ASCII data, views and large collections on both targets. Exercise side effects and unsupported types.

## Decision and evidence

Lower formatting through [the checker](../src/check/display.rs), using a shared table for string escapes. The [display tests](../tests/conformance/display.rs) execute the guide and compare the entire output of 10,000 Unicode pairs against an independent Rust result. [Checker tests](../tests/check.rs) cover unsupported types inside collections and unions.
