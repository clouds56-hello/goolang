# RFC 0037 · Typed reductions

**Status** Implemented, tuple truth superseded by [0127](0127-tuple-truth.md)
**Opened** 2026-12-16
**Related work** [Python primitives](0009-python-primitives.md), [ranges](0011-ranges-and-buffers.md), [direct queries](0036-direct-queries.md)

## Problem

Checking whether any byte in a packet is nonzero currently needs a callback. Totaling a list of fixed-width counts as an arbitrary precision integer requires a fold or a copy of the input. Both operations should work with the same collection types as `for`.

## Guide

```rust
fn main() {
  let counts = [2147483647, 1];
  println(counts.sum(), counts.sum(0n));
  println(sum([1, 2, 3], 0.5), b"ABC".sum(10));
  println(any(b"\x00\x01"), all(["go", ""]), all([1, 2, 3]));
  println([[], [3]].any(), [None, None].any());
  println(any([]), all([]), sum([]));
  let rows = zip(["a", "b"], [1, 3]);
  println(rows.all(row => row.1 > 0));
}
```

This prints

```text
-2147483648 2147483648
6.5 208
true false true
true false
false true 0
true
```

`sum(["3", "4"], 0)` is a type error. Parse each number first with `["3", "4"].map(s => int(s)).sum()`. This RFC originally required a predicate for a tuple row. [RFC 0127](0127-tuple-truth.md) gives each tuple a true value. Use `rows.all(row => row.1 > 0)` to test a field.

## Rules

- `any(xs)` visits elements until the first true value. `all(xs)` stops at the first false value. Use the built-in conversion of `bool(item)`. This includes numbers, text, binary sequences, collections, ranges, booleans and `None`. An element without that conversion needs an explicit predicate. The two-argument forms still require a function returning `bool`.
- For an empty input, `any` returns false and `all` returns true. If the input is a bare empty list literal in a one-argument call, use `[bool]`. Each item of a dictionary is a key. Each item of a binary input is an `i32` octet.
- `sum(xs)` starts with zero of the numeric element type. `sum(xs, start)` accepts a numeric initial value. Its result has the same type as adding the two numeric types. From lowest to highest these are `i32`, `int`, `float` and `complex`. The wider type is the accumulator type for the entire operation. Convert the start once before processing any items, including an empty input. A bare empty list literal in a sum uses `[i32]`, giving `sum([]) == 0` and preserving the type of an explicit start.
- Apply the usual addition rules from left to right, including wrapping `i32` results, scalar resource limits, and the order of floating-point rounding. An implementation may use compact range arithmetic where this produces the same result and failures. A predicate must still run once per visited item.
- Evaluate the input and any additional argument once in source order before visiting any item. Keep the input snapshot. Support function calls and receiver calls. Existing local values, declarations and callable fields keep their normal resolution.

## Alternatives and costs

Making every sum arbitrarily precise would change the type and wrapping behavior of existing programs. Requiring the starting value to have the exact element type would make an arbitrary precision total expensive for `i32` data. The additional argument gives a concise choice of precision. Explicit predicates remain the way to interpret application-specific values.

## Compatibility

These forms previously failed arity checking, apart from existing calls with a single numeric iterable. No new type, keyword, host representation or implicit condition conversion is needed.

## Verification

Test bare and typed empty inputs, nonnumeric values, zeros, nonfinite values, all pairs of numeric types, cancellation, promoted overflow, dictionaries, ranges, binary views and nested lists. Check effects, predicates, user declarations and diagnostics. Compare results and errors on both targets, including imports and package permutations.

## Decision and evidence

Use the existing `bool` conversion and the numeric result of `+`. A predicate can handle values with no automatic conversion. The [execution tests](../tests/conformance/reductions.rs) cover all pairs of numeric types, left-to-right rounding, empty inputs, collection truth, callback selection and conversion failures. [Python tests](../tests/python.rs) check native return types. [Checker tests](../tests/check.rs) reject invalid starts, elements, predicates and arities. The [range tests](../tests/conformance/reductions.rs) cover 865 valid input triples and check a sum that would exceed the [scalar limit](0012-scalar-expansion.md) before falling back within it. [Wasm host checks](../tests/wasm.rs) retain large totals through collection. The [traffic example](../examples/traffic.goo) computes totals beyond the `i32` limit and checks error bytes.
