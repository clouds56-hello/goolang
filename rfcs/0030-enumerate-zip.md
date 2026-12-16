# RFC 0030 · Enumerating and combining iterables

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Ranges and buffers](0011-ranges-and-buffers.md), [destructuring](0015-destructuring.md), [comprehensions](0023-comprehensions.md), [union context](0028-union-context.md)

## Problem

Displaying numbered rows currently requires a separate counter. Reading names and counts together requires two indexes, a bounds check or two optional lookups. The same traversal should work for strings, ranges and keyed data.

## Guide

```rust
fn main() {
  let names = ["tea", "梨", "water"];
  let counts = [2, 5];
  for (i, (name, count)) in names.zip(counts).enumerate(1) {
    println(f"{i}. {name} × {count}");
  }
  let marks = [f"{i}:{c}" for (i, c) in enumerate("海🌙")];
  println(marks);
  let readings = b"AZ" |> zip(range(7, 0, -2));
  println(readings, readings.len());
}
```

This prints

```text
1. tea × 2
2. 梨 × 5
["0:海", "1:🌙"]
[(65, 7), (90, 5)] 2
```

`zip([], counts)` has no element type for its first input. Use `zip(list::<str>(), counts)` or give the result the type `[(str, i32)]`. For a single zipped input destructure a one-field tuple with `(value,)`.

## Rules

- `enumerate(xs)` creates a list of `(i32, T)` pairs for elements of type `T`. `enumerate(xs, start)` begins at the given `i32`. The default is zero. Index addition follows the language's ordinary wrapping `i32` arithmetic.
- `zip(a, b, ...)` creates a list of tuples in argument order. Stop at the length of the shortest input. `zip(xs)` yields one-field tuples and `zip()` yields the empty list of unit values.
- Each input follows `for` iteration. Strings yield Unicode scalars. Buffers, views and ranges yield `i32` values. A dictionary yields keys in insertion order. A set yields members in ascending order. Lists retain their element type. Each argument expression runs once in source order, including arguments after an empty iterable. A mutable binding used as input supplies its value at that point.
- Accept ordinary calls, receiver calls and pipes. Preserve local functions and declared overloads. A callable field on a record remains callable. In an expected list of tuples, matching fields can provide element types for list literals, including empty lists and nested calls.
- A saved result is an ordinary list that can be indexed, displayed, passed to another function, compared or traversed repeatedly. Each direct `for` or comprehension can generate rows as needed. Compose directly nested `zip` and `enumerate` calls without an intermediate list. Evaluate all input expressions before visiting any rows. A `continue` advances every input and a `break` or `return` stops further work. A closure captures the row's values.
- Use the same structured loop lowering for both targets. Scan string inputs with independent cursors. Keep every live input and saved row reachable by the collector. Apply existing type size, index and memory rules.

## Alternatives and costs

Manual indexing works for lists. It complicates Unicode traversal and makes an unequal length easy to miss. Stateful iterators would require new types and rules for repeated traversal and host access. Ordinary lists fit existing collection methods. A saved list consumes space proportional to its rows, so a direct loop should avoid that allocation.

## Compatibility

No keywords, host layouts or new public types are required. The package resolves declared functions before built-ins. The order of declarations has no effect on which call is selected.

## Verification

Run the guide, mixed sources, empty and uneven lengths, single-input and multi-input tuples, Unicode, byte snapshots, effects, callbacks, captures and large ranges. Reject invalid arity, input and start types, incomplete element types and bad destructuring. Check for redundant list construction in direct loops, compare artifacts under package permutations and exercise all supported runtimes.

## Decision and evidence

Use a shared traversal for direct consumption and collect it when a list value is needed. The [execution tests](../tests/conformance/traversal.rs) run the guide, consume prefixes of billion-element ranges, check snapshots and verify that declarations, local functions and callable fields retain their meaning. The [checker tests](../tests/check.rs) count generated list and tuple allocations and reject invalid types and patterns. Immediately unpacked row tuples use their component registers. Retained subtuples are packed once. The [Wasm host tests](../tests/wasm.rs) and [Python host tests](../tests/python.rs) compare saved rows and retained values across collections. The [playlist](../examples/playlist.goo) demonstrates nested traversal in a comprehension.
