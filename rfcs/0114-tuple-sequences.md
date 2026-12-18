# RFC 0114 · Tuples as typed sequences

**Status** Implemented, tuple truth superseded by [0127](0127-tuple-truth.md)
**Opened** 2026-12-18
**Related work** [Destructuring](0015-destructuring.md), [Numbering and pairing](0030-enumerate-zip.md), [Direct queries](0036-direct-queries.md), [Reductions](0037-typed-reductions.md), [Prefix alternatives](0053-search-patterns.md), [Value search](0085-value-search.md), [Literal selection](0106-literal-selection.md), [Typed callbacks](0111-prelude-callbacks.md)

## Problem

Five judges give marks for a performance. A tuple can express exactly five marks in the type of a function parameter. To total the marks or test every score, the function currently has to name the fields one at a time or copy them into a list. A similar problem arises with tuples returned by `partition`, `divmod` and `as_integer_ratio`.

## Guide

```rust
fn main() {
  let samples = (8, 5, 8);
  println(samples.len(), samples.sum(), 5 in samples);
  println(samples[1], samples[1..], samples.count(8));
  for (slot, value) in samples.enumerate(1) {
    println(f"{slot} = {value}");
  }

  let station = ("dock", 3);
  println(station.len(), station.0);
}
```

```text
3 21 true
5 [5, 8] 2
1 = 8
2 = 5
3 = 8
2 dock
```

All three samples have type `i32`. You can loop over them, search them and read a position chosen at runtime. A slice gives a list, whose length can vary.

The station has two different field types. Its length is still two. Use `station.0` for the name or write `let (name, number) = station;`. The expression `station[0]` is an error because bracket access needs one element type, even for a constant position. To iterate over either kind of value, give every position the same union type, for example `let row: (str | i32, str | i32) = ("dock", 3);`.

## Rules

- `len(t)` and `t.len()` return the number of fields of any nonempty tuple as an `i32`. Evaluate the complete receiver once, including every field of a literal in source order. An exit in a field still exits. A subsequent query or callback cannot skip constructing an earlier field.
- A tuple with one or more fields of the same static type `T` is an iterable of `T`. Compare the types after expanding aliases. A field that exits unconditionally contributes no value. A pair `(T, T)` works inside a generic function. A pair `(T, U)` with two independent parameters has no single element type. Keep every tuple's own arity, field types and representation.
- Use field order for iterations, comprehensions, `zip`, `enumerate`, sequence queries and collection constructors. Keep the consumer's existing constraints. For example, `(2, 3).sum()` yields `5`, `("a", "b").sum()` is an error, `bytes((65, 66))` gives `b"AB"`, and `dict((("a", 1), ("b", 2)))` collects two pairs. A tuple is one argument to a callback, so `[(2, 3), (4, 5)].map(sum)` yields `[5, 9]`. Lexical resolution and method priority remain unchanged.
- For `t[i]` require `i: i32` and `0 <= i < t.len()`. Fail at runtime for a bad position. Use `get` for an optional result or an eagerly evaluated fallback. Apply the strict bounds of ordinary half-open and inclusive slices. A slice yields `[T]`, including `t[..]` and a slice with static bounds. Keep a direct traversal until a list value is needed. A slice shares its elements with the original tuple. Use `list(t)` to collect all the fields explicitly. Indexed assignment, slice assignment and list updates still require a supported destination.
- Membership, `contains`, `count` and `index` compare whole elements using the list equality rules. Search bounds follow [RFC 0085](0085-value-search.md), including negative bounds. Continue to treat a tuple supplied as the pattern for `startswith` or `endswith` as alternatives, including a mix of buffer types.
- A consumer that knows its element type can supply that type to the fields of a fresh tuple literal. A direct subscript can pass the result context to all eligible fields. A direct partition subscript such as `b"a=b".partition(b"=")[0]` can select an editable byte literal when the context expects `bytearray`. A positional projection such as `.0` still guides only the selected field. Matching evidence in a sequence literal can complete a missing type, as in `([], [1]).map(len)`. Preserve stored types and reject incompatible fields. Never form a union solely to allow iteration.
- A result such as `let values: [i32] = id((1, 2)).reversed();` specifies a list of output values. The input to `id<T>(x: T) -> T` can still be a tuple, range, string, binary sequence, set or dictionary. A direct overloaded call supplies its own result when more than one signature matches the argument names and count. Preserve the usual list context for `id([])` and for branches that depend on it. Resolve any visible method or lexical function as usual.
- The single field in `(x,)` can supply one row. Empty parentheses `()` still denote unit. This RFC originally excluded tuple truth. Under [RFC 0127](0127-tuple-truth.md), `(0, 0).any()` tests two integers and gives `false`. The call `[(0, 0)].any()` tests one nonempty tuple and gives `true`.
- The Wasm layout remains one word per field. Its indexed load checks the unsigned position against the static arity before computing a field address. CPython keeps a native tuple, rejects negative positions and uses a native subscript. Direct traversal requires no input list. Both targets keep the tuple and reachable elements live while they are in use.

## Alternatives and costs

An implicit union for every mixed tuple would introduce tags and conversions on each read, including in previously unboxed groups of fields. Restricting brackets to constant positions would duplicate `.0` and still leave loops without an element type. A tuple result for a dynamic slice would require types whose arity depends on runtime values. The list result keeps those operations within the existing type system. Saving a slice costs one list and a copy of the selected slots.

## Compatibility

Existing field projections, unpacking, tuple patterns, prefix alternatives, collection truth rules and function signatures retain their meaning. Programs that tried to use tuples as sequences can now succeed. The same applies to a generic wrapper around another iterable when a list result previously forced the input to be a list too. Diagnostics for `count`, `index` and `dict` now describe the additional inputs. The public Wasm and Python tuple representations stay the same. Rust tools matching the intermediate representation exhaustively must handle `Op::TupleIndex(Reg, Reg, u32)`. The last operand is the field count.

## Verification

Run the guide and a scoring example. Test singleton, mixed and nested tuples, aliases, generics, callbacks, imported functions, shadowing, control flow, comparison, collection conversion and bad bounds. Compare direct and saved traversals, exercise both hosts' public layouts and retain nested values across collection. Check wide tuples, depth limits, prior programs, package reorderings and build reproducibility.

## Open questions

[RFC 0117](0117-tuple-concatenation.md) defines concatenation. [RFC 0120](0120-tuple-repetition.md) defines repetition and its size limits.

## Decision and evidence

The [judging example](../examples/judges.goo) accepts exactly five marks. It validates every mark, sorts the values and totals the middle three. The [execution tests](../tests/conformance/tuple_sequences.rs) cover mixed fields, effects, checked positions and typed wrappers. The [IR tests](../tests/check.rs) check that a sum over a slice needs no list allocation. Both [Wasm](../tests/wasm.rs) and [Python](../tests/python.rs) call the same [public functions](../tests/fixtures/tuple_sequences.goo) with host tuples.

The prototype read a tuple with 16,383 integer fields on both targets. Adding one more field reached the existing expanded type limit. During testing, treating every unknown return type as independent lost the type of an empty list in a branch. The checker now distinguishes a direct overloaded call from a missing type in a branch. The [package tests](../tests/cli/modules.rs) also check imported functions and the priority of receiver methods.
