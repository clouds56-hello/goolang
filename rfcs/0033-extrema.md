# RFC 0033 · Selecting minima and maxima

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Generic data](0004-generic-data.md), [keyed collections](0010-keyed-collections.md), [traversal](0030-enumerate-zip.md)

## Problem

Finding the best score with `fold` requires an initial value. A made-up sentinel can be a real score. Looking up the player afterwards visits the list twice and can select the wrong record on a tie. A sequence can also be empty.

## Guide

```rust
struct Run { name: str, seconds: i32 }

fn main() {
  let runs = [
    Run { name: "Jo", seconds: 38 },
    Run { name: "Ada", seconds: 35 },
    Run { name: "Lin", seconds: 35 },
  ];
  if let Option::Some(best) = runs.min_by(r => r.seconds) {
    println(best.name, best.seconds);
  }
  let empty: Option<int> = max([]);
  println(empty, "海ab".min(), b"AZ".max());
  println(min(12, 3, 7), 9.max(5), LIMIT);
}

const LIMIT: int = max(10, 2 ** 12);
```

This prints

```text
Ada 35
Option::None Option::Some("a") Option::Some(90)
3 9 4096
```

`min(runs)` fails because a record has no natural order. Select a key with `min_by(runs, r => r.seconds)`. To find the smallest name instead, use `runs.min_by(r => r.name)`.

## Rules

- `min(input)` and `max(input)` return `Option<T>` for an iterable with element type `T`. Use `Option::None` for an empty input. Each nonempty result contains the original element. A unique expected `Option<T>` can supply the element type for an empty list.
- `min_by(input, key)` and `max_by(input, key)` take a function `(T) => K`. Evaluate the input and the function expression once. Invoke the function once per visited element in iteration order. An empty input makes zero calls. Keep the earliest element among equal keys. Report an invalid key before advancing. Never compare the payloads.
- Use ordinary `for` order, including Unicode scalars, raw octets, dictionary keys, set members and composed traversals. A range without a key function can use its endpoints. Avoid copying an entire input just to keep the current winner.
- With two or more arguments, `min(a, b, ...)` and `max(a, b, ...)` select one of the arguments and return `T` directly. Evaluate all arguments once, left to right, before selection. All must have the same type. An expected result type can guide literals, and the first argument supplies the type for subsequent ones. Support scalar calls in constant expressions.
- Order keys consistently with the [keyed collections](0010-keyed-collections.md). Use signed numerical order for `i32`, `int` and `float`, `false` before `true`, Unicode scalar order for `str`, and octet order for `bytes`, `bytearray` or `memoryview`. Keys of type `None` all compare equal. Treat either sign of floating-point zero as equal and preserve the winning sign. NaN fails even as the only key.
- Support free calls and receiver syntax. Preserve declared functions and callable record fields. A missing input, unsupported key type, mismatched arguments or incorrectly typed callback is a checking error. Invalid constant operations fail while checking. Preserve ordinary constant short-circuiting.

## Alternatives and costs

Failing on an empty input would be concise but would require an extra length check in callers that can recover. Always returning `Option` adds a redundant branch for two or more arguments. Separate `_by` names avoid ambiguity between a key function and a second ordinary value. Keeping the winning key alongside the element costs one additional live value and avoids repeated callback effects.

## Compatibility

These are built-ins resolved after user declarations. No keywords, new host layouts or changes to collection storage are needed. The existing `Option` representation works on both targets.

## Verification

Run the guide and check empty inputs, first-winner ties, both signs of zero, infinities, NaN, large integers, Unicode text, byte views, keyed records, nested traversals, callback order, snapshots and shadowing. Exercise package permutations, host retention and very large compact ranges on Wasm and all supported CPython versions.

## Decision and evidence

Use strict comparisons to keep the first winner. The [selector](../src/check/calls/ordering.rs) keeps the item and key live across loop iterations and builds a single optional result. A plain range compares its first and last elements, even with a negative step or a direct [reversal](0035-reversed.md). [Execution tests](../tests/conformance/ordering.rs) run the guide and compare selected positions against a Rust calculation over 150 input lists. [Checker tests](../tests/check.rs) cover invalid constant operations, arguments and callbacks. The [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) host tests exercise empty and large inputs, collection of temporary rows and preservation of the selected payload.

Plain byte buffers and memory views can select an octet in bulk.
The compiler checks for empty input before reducing the visible bytes.
A keyed selection keeps the normal callback loop. Tests in
[ordering](../tests/conformance/ordering.rs) cover mutable snapshots,
empty views and selector order. [The runtime](../runtime/src/evaluate/text/input.rs)
scans bounded blocks even for a large host view.
