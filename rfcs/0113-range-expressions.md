# RFC 0113 · Bounded ranges as values

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Core expressions](0002-language-core.md), [Compact ranges](0011-ranges-and-buffers.md), [Comprehensions](0023-comprehensions.md), [Typed reductions](0037-typed-reductions.md), [Record updates](0047-record-updates.md), [Integer range patterns](0073-integer-range-patterns.md), [Uniform calls](0083-uniform-calls.md), [Inclusive slices](0110-inclusive-slices.md)

## Problem

A program can loop over `for day in 1..=7`. To save the very same week for later, the programmer must change the notation, calculate the exclusive stop and write `let days = range(1, 8);`. Passing a bounded interval to a function or using it for a membership check needs the same translation.

## Guide

```rust
fn main() {
  let hours = 9..17;
  println(9 in hours, 17 in hours);
  println(hours.start, hours.stop, hours.len());

  let days = 1..=7;
  println(list(days.step_by(2)));
  println((1..=100).sum());
}
```

```text
true false
9 17 8
[1, 3, 5, 7]
5050
```

The store opens at 9 and closes at 17. The half-open interval `9..17` contains eight hours. The inclusive interval `1..=7` includes Sunday. Both are compact `range` values, so a program can save them, test membership or sum a long progression without building a list.

Use parentheses for a method on the whole interval. In `1..5.sum()` the method belongs to `5`. Write `(1..5).sum()` to get `10`. To count down or use a step other than one, keep using `range(7, 0, -2)`.

## Rules

- `start..stop` and `start..=last` are expressions of type `range`. Both endpoints are required and have type `i32`. Use step one. Include the start and exclude the stop. In the inclusive form include the last element by using `last + 1` as the exclusive stop. A start at or beyond that stop gives an empty range. Keep the actual start and stop even when the interval is empty.
- Evaluate the two endpoints once in source order. Return, propagation, loop exits and short-circuiting work as in other expressions. Check both operands even when control flow can skip one. The punctuation has no name to resolve. A local named `range` can control a call to `range(n)` without changing `0..n`.
- In value expressions the range operators bind more tightly than membership and comparisons, and more loosely than shifts and arithmetic. Thus `i in a + 1..b * 2` tests membership in `(a + 1)..(b * 2)`. Parenthesize a bitwise endpoint such as `(mask & 7)..10`. Reject chained delimiters such as `1..3..5`.
- Keep top-level delimiters in direct `for` sources, comprehension sources and subscripts. For example, `xs[lo..hi]` slices `xs` and `for i in lo..hi` iterates directly. These contexts still accept complete expressions on each side, including bitwise operations. Parentheses, blocks and call arguments can contain ordinary range values. `for i in (a..b)` iterates a constructed value. `xs[(a..b)]` attempts to index with a range and fails the usual index type check.
- Keep range patterns, list rests and record updates. In `Event { hours: 9..17, ..base }` the first delimiter builds a field value and the second selects the update base. A second base is an error. Neither bound can be omitted in a value, even though slices and patterns support omitted bounds.
- Keep the limits of [RFC 0011](0011-ranges-and-buffers.md). A constructed range must have both an exclusive stop and a length representable as `i32`. Reject an inclusive last value of `2147483647` at evaluation before adding one. Reject a length above `2147483647` at construction. Neither error is evaluated in a skipped branch. Direct loops and comprehensions still use a final-element test and can visit `2147483647` or break out of a longer interval.
- Apply the existing `range` operations and host layouts. Wasm stores four signed words. CPython receives a native `range`. A range remains a managed value and cannot appear as a scalar constant. Passing ranges to functions, selecting overloads, storing them in collections and capturing them in closures follow the ordinary rules.

## Alternatives and costs

Using only the existing constructor avoids a new precedence level. It also asks the programmer to translate every inclusive endpoint and risks wrapping a computed stop in user code. Choosing the lowest precedence for both operators would require parentheses for a simple membership test. Widening the stop field would change the public type of `.stop` and the Wasm layout. Keeping the current representation leaves one inclusive endpoint available only to direct iterations.

## Compatibility

Existing constructors, loop bounds, slice bounds, patterns and record updates retain their meaning. Previously invalid programs can now compile or get a more specific diagnostic. Tools matching Rust syntax nodes exhaustively must handle `ExprKind::Range(Box<RangeExpr>)`. The new node carries both bounds, an inclusive flag and the source span of the separator. The existing `Iteration` and `SliceBounds` structures keep their shapes.

## Verification

Run the guide and an example assigning bib numbers to groups. Check precedence, missing endpoints, mixed types, lexical names, defaults, closures, records, membership, comprehension guards, early exits and values close to both signed extremes. Compare half-open ranges with the two-argument constructor, check current syntax for regressions and reorder package files and declarations. Test native host values, memory use, collection, length and stop errors, and byte-for-byte agreement across build profiles.

## Open questions

An unbounded progression or an interval with arbitrary-precision endpoints would require different size and traversal rules. Both are outside this proposal.

## Decision and evidence

The [parser](../src/parser.rs) leaves the outer separator to an existing loop, slice or update and parses a value everywhere else. A prototype treated `P { ..p ..s }` as one base and hid the second update. Parsing the base with its own delimiter rule restored the two source locations. A field such as `hours: 9..17` still accepts a range. The [record tests](../tests/record_updates.rs) also cover a missing comma before an update.

The [checker](../src/check/sequences.rs) uses the same compact operation as the existing constructor. It validates the inclusive stop before the addition. A comparison of 6,912 half-open expressions with constructor calls found identical binaries for the 4,332 valid pairs and matching errors for the rest. Independent host checks agreed on 11,843 valid inputs and 2,445 failures, including both signed extremes and overlong progressions.

The [execution tests](../tests/conformance/range_expressions.rs) cover the guide, precedence, effects, exits, captures and direct iteration. The [host fixture](../tests/fixtures/range_expressions.goo) checks native types, constant storage for long intervals and 12,000 ranges retained through collection on [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs). The [order tests](../tests/order.rs) compare the half-open form with a constructor across files. The [race bib example](../examples/bibs.goo) uses both forms in record fields.
