# RFC 0128 · Collecting tuple columns

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Enumerate and zip](0030-enumerate-zip.md), [Direct queries](0036-direct-queries.md), [Uniform calls](0083-uniform-calls.md), [Dictionary projections](0091-dictionary-projections.md), [Tuple arguments](0125-tuple-arguments.md), [Adjacent pairs](0126-pairwise.md)

## Problem

A scorekeeper has entries of type `(str, i32)`. The labels go to a chart and the scores to a calculation. Two calls to `map` visit every entry twice. With a computed source it is also easy to call the producer twice. The row type already tells us how many columns to collect and what each contains.

## Guide

```rust
fn main() {
  let results = [("Ada", 7), ("Lin", 9)];
  let (names, points) = results.unzip();
  println(names, points.sum());
  println(zip(names, points));
  let empty: ([str], [int]) = unzip([]);
  println(empty);
}
```

```text
["Ada", "Lin"] 16
[("Ada", 7), ("Lin", 9)]
([], [])
```

The first field of every entry goes into `names`. The second goes into `points`. The rows keep their original order. To pass all the columns on to `zip` at once, write `zip(...columns)`.

A dictionary normally yields keys. With `let scores = {"Ada": 7, "Lin": 9};` the call `scores.unzip()` fails because the keys are strings. Use `scores.items().unzip()` to collect names and scores together.

## Rules

- Add `unzip(xs)` to the prelude. It takes one positional iterable and supports `xs.unzip()` and typed function references. Use the ordinary lexical lookup and receiver priority rules.
- Each element must have one fixed tuple type `(A, B, ...)`. The result type is `([A], [B], ...)`. Keep nested fields intact, including other tuples and functions. A singleton row produces `([A],)`. Unit `()` is not a tuple, so `zip().unzip()` is a type error. A list of lists has no fixed row width and is also rejected.
- A complete expected tuple of lists supplies the corresponding row type. This works through `zip`, for example `let parts: ([str], [int]) = zip([], []).unzip();`. Without a row or result type `unzip([])` lacks even a column count. Give the whole result an annotation before selecting a column.
- Evaluate the source once, with the usual effects of its arguments and traversal bounds. Then read the selected rows once in order. Append each field to its own fresh list. An empty source still produces one empty list per field. Copy each stored value as an ordinary list element, keeping its managed references alive.
- `zip` stops at the shortest input. Unzipping its result recovers those prefixes and has no access to any tail that was skipped. A direct producer can supply fields without building a temporary list or packing the outer row. A stored list of rows is unchanged.
- Apply the usual type size limit to the complete result. Before allocating its lists, require `row_count <= 4_194_304 / column_count` with integer division. A larger result raises an assertion on Python or traps on Wasm. This bounds the total number of output slots even for a compact range with many columns. It does not count objects referenced by individual slots.

## Alternatives and costs

Separate projections can be simpler when only one column is needed. Use `rows.map(row => row.0)` in that case. Python's `zip(*rows)` can transpose a variable number of rows, but empty input loses the column count. Goolang spreads a fixed tuple of arguments. Giving `unzip` its own name retains static column types and handles empty inputs. Collecting all columns uses space proportional to their combined length.

## Compatibility

This adds no keyword or host layout. A previously unresolved call may now use the prelude. Existing declarations, local bindings, callable fields and receiver methods keep their priority. Another file's helper still requires qualification or an explicit import. No migration is required.

## Verification

Run the guide and check empty, singleton, wide, mixed and nested rows. Compare stored rows with direct zip, dictionary, enumeration and adjacent pair inputs. Check source effects, typed callbacks, error spans, inference and lookup under package permutations. Check both sides of the slot limit and keep a column of closures alive after releasing its input. Compare the results on Python and WebAssembly.

## Open questions

Transposing rows of dynamic width would need a separate decision on unequal lengths and empty inputs.

## Decision and evidence

Use the known row type to produce a fixed tuple of lists in one traversal. The [scoreboard](../examples/scoreboard.goo) computes the distance to the leader for each player. The [execution tests](../tests/conformance/unzip.rs) cover empty inputs, ordering, field types and lexical lookup. The [checker tests](../tests/check.rs) check allocation counts and type growth. The [host fixture](../tests/fixtures/unzip.goo) exercises the size limit and closure retention.

An isolated prototype preserved the binaries of 12,405 valid programs in a 93,184-case comparison. Both targets passed 32,000 generated cases per host. A shared limit keeps the maximum allocation independent of row width. The prototype accepted 2,097,152 pairs and rejected one more before allocating the result lists.
