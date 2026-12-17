# RFC 0039 · Sequence windows and endpoints

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Ranges and slices](0011-ranges-and-buffers.md), [reversed traversal](0035-reversed.md), [direct queries](0036-direct-queries.md), [list patterns](0038-list-patterns.md)

## Problem

A page can be shorter than requested. An ordinary slice requires its caller to check the exact bounds, while a prefix can simply end at the last available item. Also, slicing three items out of a large reversed traversal currently builds the whole intermediate list. Both cases should be easy to express without giving up strict checks for an exact interval.

## Guide

```rust
fn main() {
  let names = ["Ada", "海", "Lin"];
  let page = names.enumerate(1).drop(1).take(5);
  println(page);
  println(page.first(), page.last());
  println(names.drop(3).first());

  let ids = range(2147483647);
  println(ids.reversed()[2..5]);
  println(ids[10..20].sum());
  println("Aé海🌙".drop(1).take(2));
}
```

This prints

```text
[(2, "海"), (3, "Lin")]
Option::Some((2, "海")) Option::Some((3, "Lin"))
Option::None
[2147483644, 2147483643, 2147483642]
145
["é", "海"]
```

The exact slice `names[1..6]` fails at runtime. Use `names.drop(1).take(5)` for up to five names after the first. A count such as `2n` has type `int` and is rejected. Supply an `i32` count.

## Rules

- `first(input)` and `last(input)` return `Option<T>` for any iterable of `T`. An empty input yields `Option::None`. An element whose own value is `None` still yields `Option::Some(None)`. The last row of a zip is the last complete row.
- `take(input, n)` returns a list of the first `min(n, len(input))` items. `drop(input, n)` returns the remaining list. A negative `i32` count fails at runtime. Both operations accept zero. Strings yield Unicode scalars of type `str` and binary inputs yield `i32` octets. Dictionaries supply keys in insertion order and sets use their ordinary iteration order.
- The free functions and methods have the same meaning. Package functions, local function values and callable fields keep their existing precedence. An expected list type or option type can supply the element type of an empty list, as in `let end: Option<int> = last([]);`.
- Evaluate the input, then each count or slice bound once in source order, even on empty inputs. Validate the interval after evaluating both bounds. Earlier inputs remain snapshots. Callbacks inside an already completed `map` or `filter` still run for every appropriate item.
- The half-open slice `input[lo..hi]` keeps the strict rule `0 <= lo <= hi <= len(input)`. Omitted bounds default to zero and the length. The result type of each previously supported slice is unchanged.
- A range slice produces a compact `range` with the original step. A boundary inside the range denotes the value at that index. A boundary at the end denotes the original exclusive stop, even when the next arithmetic step would exceed `i32`. An already empty range retains all three fields. For example, `range(8, 0, -3)[1..]` has start `5`, stop `0` and step `-3`.
- A direct slice or count operation on `zip`, `enumerate`, `reversed`, `take` or `drop` can pass the selected interval to the next consumer. Position zero of the result is the first retained row. An enumeration inside the interval keeps its original numbering. One outside the interval starts at its own initial index. Reversal always acts on the rows available at that point.
- A saved `take` or `drop` result and a named list rest have ordinary list semantics. A direct consumer may skip every unused row. Both targets use the same types, snapshot rules and bounds checks.

## Alternatives and costs

Clipping every slice would hide incorrect exact lengths and change existing programs. A dedicated iterator type would add another set of collection and host interfaces. Reusing list types preserves function signatures. A saved result still requires storage for all retained elements. Locating a scalar boundary on Wasm may scan the preceding UTF-8 bytes.

## Compatibility

Range slices become legal. The four new functions use ordinary built-in lookup and introduce no reserved words. The target interfaces already describe lists, ranges and options. No new runtime type is needed.

## Verification

Compare direct compositions with ordinary saved lists, including mixed Unicode widths, asymmetric zip lengths, nested reversals and enumerations. Include the largest valid length and step, empty and singleton intervals, endpoint options, typed empty lists, call precedence and side effects. Test out-of-range bounds and negative counts on both targets. Check host values after collection, declaration permutations, imported functions, compact range reductions and bounded allocation.

## Decision and evidence

Keep exact slices strict. [RFC 0110](0110-inclusive-slices.md) extends these checks to slices with an inclusive end. Use `take` and `drop` for partial pages, and return options for endpoint queries. Reusing a range's exclusive stop keeps extreme bounds representable. The [window tests](../tests/conformance/windows.rs) compare all intervals of a mixed-width string, including reversed prefixes, and exercise snapshots, invalid bounds, user functions and typed empty inputs. The [Python tests](../tests/python.rs) compare native ranges, bounds and reductions. The [Wasm tests](../tests/wasm.rs) query a large range under a memory bound and retain numbered text across collection. The [history example](../examples/history.goo) keeps original entry numbers on each page.
