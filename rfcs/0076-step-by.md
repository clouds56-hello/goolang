# RFC 0076 · Sampling an iterable with `step_by`

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Paired rows](0030-enumerate-zip.md), [Reversal](0035-reversed.md), [Direct queries](0036-direct-queries.md), [Windows](0039-sequence-windows.md)

## Problem

A program reading a time series may need just one reading in every sixty. A filter over numbered rows works, but it can visit millions of rows just to find the last sample. Sampling should also preserve the relationship between each retained reading and its timestamp.

## Guide

```rust
fn main() {
  let stops = ["A", "B", "C", "D", "E", "F"];
  println(stops.enumerate(1).step_by(2));
  println(stops.reversed().step_by(2));
  println(stops.step_by(2).reversed());
  println("日a月b火" |> step_by(2));
  println(step_by(range(2147483647), 1000000000));
}
```

```text
[(1, "A"), (3, "C"), (5, "E")]
["F", "D", "B"]
["E", "C", "A"]
["日", "月", "火"]
[0, 1000000000, 2000000000]
```

The first item always qualifies when there is one. Reversing first starts at the last stop. Reversing the sampled list starts at the last selected stop. Use `stops.drop(1).step_by(2)` to select the second, fourth and sixth stops.

The argument is an `i32`. A call such as `stops.step_by(2n)` is a type error. A zero or negative step fails at runtime, including on empty inputs.

## Rules

- `step_by(items, k)`, `items.step_by(k)` and `items |> step_by(k)` select positions `0, k, 2*k, …` strictly below the input length. The result has type `[T]` for an iterable of `T`. For an empty input the length is zero. Otherwise it is one plus the integer quotient of `len - 1` by `k`.
- Each step must be positive. A step greater than the length of a nonempty input selects exactly one item. Repeated sampling must work even if the product of the two steps would exceed `i32`. The step counts positions in the immediate input, including on a descending range.
- A string supplies Unicode scalars. A binary sequence or a view supplies `i32` octets. Dictionaries supply keys in insertion order and sets supply members in ascending order. Zip stops at its shortest input before sampling. An earlier enumeration keeps its numbers, and an enumeration after sampling assigns new ones.
- Evaluate the receiver and then the step exactly once in source order. Check the step before any subsequent arguments or consumers. Earlier calls to `map` or `filter` finish their callbacks. An iterable expression keeps its value if a later argument reassigns a binding.
- Use ordinary built-in resolution, including callable members and package or local declarations. A known element type can flow through the call into an empty list. Sampling adds no syntax or keywords.
- A saved result is an ordinary list. Direct queries, windows, loops and comprehensions can read only the selected rows. A slice or index checks the sampled length. `get`, `first` and `last` return the usual options. Positions reported by a search count retained items.
- Preserve constant-work length, indexing, integer sums, extrema and predicate-free truth queries on a compact range. A direct sequential scan of a UTF-8 string must avoid repeatedly rescanning a growing prefix. These rules apply to Wasm and standalone CPython bytecode.

## Alternatives and costs

[Rust's `Iterator::step_by`](https://doc.rust-lang.org/std/iter/trait.Iterator.html#method.step_by) motivates the name and first-item rule. Goolang uses the same list result as `take` and `drop`. A third slice operand would need separate semantics for type-preserving range slices and shared contiguous buffer views. Negative steps would overlap with `reversed` and leave the starting position ambiguous.

The compiler needs to track how positions in a sampled window map back to its source. A UTF-8 cursor must move over skipped characters. Keeping a complete sampled list still costs space proportional to its length.

## Compatibility

Existing source spellings, slices, compact range values, host interfaces and the package compilation model stay unchanged. An application can still declare a function or method named `step_by`.

## Verification

Compare composed traversals with materialized lists and independent references on mixed-width text, binary views, compact ranges and unequal zipped inputs. Cover empty results, signed limits, huge steps, repeated sampling, reversed windows, original and fresh numbering, callback order, captured bindings and short circuits. Check bounds, bad arguments, package resolution, allocation, artifact reproduction and both host interfaces.

## Decision and evidence

Use a positive step and the existing list result. [Window projection](../src/check/traversal/windows.rs) keeps strides in source positions. For example, `range(-2147483648, 2147483647, 2147483647).step_by(2)` selects two values 4,294,967,294 apart. Both [range queries](../src/check/calls/ranges.rs) and indexing handle this case without representing the difference as an `i32` step.

The [guide and traversal tests](../tests/conformance/sampling.rs) exercise slices, reversals, invalid steps and evaluation order. The [host fixture](../tests/fixtures/sampling.goo) compares sampled ranges with Python slicing and keeps characters in saved closures across Wasm collection. Generated checks compared 132,482 range cases and 1,344 compositions with independent answers on all five hosts. The [forecast example](../examples/tides.goo) samples after numbering each reading.
