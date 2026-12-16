# RFC 0055 · Checking and changing case

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Case conversion](0032-case-conversion.md), [character tests](0054-character-tests.md), [buffers](0011-ranges-and-buffers.md)

## Problem

A label importer needs to compare headings while ignoring case, display a proposed title and preserve the original spelling. Lowercasing `"Straße"` and `"STRASSE"` leaves different keys. A case check must also say how to handle an input such as `"123"` that has no letters with case.

## Guide

```rust
fn main() {
  let heading = "ǆUNGLE WALK";
  println(heading.capitalize(), heading.title());
  println("Goo 42".istitle(), "42".islower(), b"G2".isupper());
  println("Straße".casefold() == KEY, "AΣ".swapcase(), "AΣ".casefold());
  let tag: bytearray = b"v2-BETA";
  println(tag.title(), memoryview(tag)[3..].swapcase());
  assert(tag == b"v2-BETA");
}

const KEY: str = "STRASSE".casefold();
```

```text
ǅungle walk ǅungle Walk
true false true
true aς aσ
bytearray(b'V2-Beta') b'beta'
```

Compare folded text with folded text. Store the original if it will be displayed. A fold can lose information. Use `payload.decode().casefold()` on UTF-8 input. The compiler rejects `b"TAG".casefold()`. Use `b"TAG".lower()` for an ASCII-only protocol.

## Rules

All methods below take a single receiver. They also work as direct calls and pipe targets. Evaluate the argument once. Existing declarations have their usual precedence, and scalar constant expressions use the same rules as dynamic calls.

Use Unicode 16.0 for `str`. A cased scalar is lowercase, uppercase or a titlecase letter. This includes characters outside the ordinary letter categories. For `bytes`, `bytearray` and `memoryview` use just ASCII uppercase and lowercase letters.

| Method | Meaning |
| --- | --- |
| `islower()` | At least one cased element exists, and every cased element is lowercase. |
| `isupper()` | At least one cased element exists, and every cased element is uppercase. |
| `istitle()` | At least one cased element exists. Each consecutive run of cased elements begins with an uppercase or titlecase element and continues with lowercase elements. |
| `capitalize()` | Titlecase the first element and lowercase the remaining elements. Preserve an empty sequence. |
| `title()` | Titlecase each element immediately following an uncased element and the first element. Lowercase the rest. |
| `swapcase()` | Lowercase uppercase elements, uppercase lowercase elements and keep all other elements unchanged. |
| `casefold()` | Apply full default case folding to a string. Only available on `str`. |

The first three methods return `bool`. The remaining methods return the receiver type, with `bytes` as the result of converting a view. A converted byte array is independent of the original. Apply the [scalar expansion limit](0012-scalar-expansion.md) to each result, counting UTF-8 bytes for strings.

Base the transformations on the original scalars. Use [Unicode case mappings](https://www.unicode.org/versions/Unicode16.0.0/core-spec/chapter-3/) including contextual final sigma for every lowercase step and the full [default folding mappings](https://www.unicode.org/Public/16.0.0/ucd/CaseFolding.txt) for `casefold`. Folding maps both small sigmas to `σ`. No operation uses a locale or performs normalization.

The first position in `capitalize` is always position zero. For example, `"  HELLO".capitalize()` produces `"  hello"`. Title boundaries in `title` and `istitle` depend on adjacent case status. An apostrophe, digit or uncased combining mark ends the run, so `"it's".title()` yields `"It'S"`. A character may expand. Both `"ß".title()` and `"ß".capitalize()` produce `"Ss"`. Applying `swapcase` twice can change the spelling.

## Alternatives and costs

A word segmenter could offer natural-language title styles, at the cost of separate language-specific rules. Here the definition follows [Python string methods](https://docs.python.org/3.14/library/stdtypes.html#str.title) and [binary methods](https://docs.python.org/3.14/library/stdtypes.html#bytes.title). A caseless comparison could be a separate operator. Exposing `casefold` also lets the caller build dictionary keys and cache computed forms. Existing equality, hashing and ordering retain their exact meaning.

## Compatibility

The new methods introduce ordinary names and preserve the package scope, public value representations and evaluation order. CPython 3.14 supplies Unicode 16.0 operations. Compatibility code must keep older supported versions in agreement. Binary methods remain ASCII-only. Text with multiple scripts or combining marks can produce titles that differ from a cultural convention.

## Verification

Execute the guide. Compare all Unicode scalars, all byte values, uncased and mixed strings and runs crossing buffer boundaries with an independent Unicode 16.0 implementation. Check full expansions, initial and final sigma, combining marks, empty inputs, mixed case and titlecase letters. Test name resolution, constants, inference, argument evaluation, errors, memory limits, package order, emitted artifacts and host calls on both targets.

## Decision and evidence

Use separate operations for display, validation and comparison. Keep the original spelling available when a folded key is stored, as in the [heading index](../examples/headings.goo). The [shared converter](../runtime/src/casing.rs) computes mappings from the original scalar and its context. The [case tests](../runtime/src/character.rs) preserve run state across Wasm blocks. [Python bytecode](../src/python/emit/casing.rs) uses the matching native operations or links the required tables and block helpers. A title check requires a boundary between cased runs. In particular, `"BB"` fails and `"B B"` passes.

The [conformance cases](../tests/conformance/case_methods.rs) cover the guide, titlecase letters, octets, final sigma before and after long combining sequences, constants, call order, the output limit and declaration precedence. [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) run the same [exported functions](../tests/fixtures/case_methods.goo) against Unicode 16.0 reference digests. The [checker](../tests/check.rs) and [package-order tests](../tests/order.rs) cover type errors and layout independence.
