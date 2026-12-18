# RFC 0129 · Flattening one level of iterables

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Comprehensions](0023-comprehensions.md), [Direct queries](0036-direct-queries.md), [Uniform calls](0083-uniform-calls.md), [Extending sequences](0097-extend.md), [Tuples as sequences](0114-tuple-sequences.md), [Collecting tuple columns](0128-unzip.md)

## Problem

Several vans deliver parcels. The warehouse needs a list of all parcels in unloading order. A van may be empty. The expression `[p for van in vans for p in van]` works, but a small function that takes batches and returns one list is also useful as a callback.

## Guide

```rust
fn main() {
  let groups = [[4, 7], [], [2], [8, 3]];
  println(groups.flatten(), flatten(groups).sum());
  println([[[1], [2]], [[3]]].flatten());
}
```

```text
[4, 7, 2, 8, 3] 24
[[1], [2], [3]]
```

Each call removes one level. The last line keeps the innermost lists. In `[(1, 2), (3, 4)].flatten()` the items appear as `[1, 2, 3, 4]`. Calling `unzip` first groups the columns, so `[(1, 2), (3, 4)].unzip().flatten()` yields `[1, 3, 2, 4]`.

The call `[("box", 7)].flatten()` is a type error. The fields of the pair have different types. Use `unzip()` to collect labels and weights into separate lists.

## Rules

- Add `flatten(groups)` to the lexical prelude. Accept one positional input. The spelling `groups.flatten()` uses the same lookup and method priority. A typed function reference such as `let merge: ([[int]]) => [int] = flatten;` uses the same operation.
- If the input yields elements of type `G` and iterating a `G` yields elements of type `T`, return a fresh `[T]`. Each level follows the ordinary iteration rules. A tuple must have a single field type at the level being traversed. Strings yield Unicode scalars as strings, binary sequences yield octets as `i32`, sets follow their usual sorted order and dictionaries yield keys in insertion order. Use `values()` to traverse dictionary values.
- A known `[T]` result can type inner list literals, including empty groups. With no evidence for the group representation, `let ids: [int] = [].flatten();` uses lists of `int`. A tuple row of known width can use `T` for each field. An incomplete field can also take its type from an agreeing peer, as in `zip([], [1]).flatten()`. Keep the input representation of independent values such as a range or string. Require an annotation if the element type is still ambiguous.
- Evaluate the source once. Finish one group before visiting the next. Empty groups contribute zero items. Keep duplicate entries and copy ordinary managed references into the result. The input is unchanged. Existing eager operations finish their work before `flatten` starts.
- A call collects at most 4,194,304 elements, as for list expansion in [RFC 0097](0097-extend.md). For rows with a fixed number of fields, check that the number of rows fits the budget divided by that width before allocating the result. Otherwise check each group's length against the remaining capacity before appending any of its items. Exceeding the limit raises an assertion on Python and traps on Wasm.
- A direct producer such as `zip` or `pairwise` can pass its component values directly to the output list. Iteration over stored groups uses the same cursor and snapshot rules as a nested comprehension. The returned value has the ordinary list layout on both targets.

## Alternatives and costs

Nested comprehensions can also filter and transform items and should remain available for those cases. A loop that repeatedly extends an immutable list can copy an increasingly long prefix each time. This operation grows one result. Recursively collecting every level would need a stopping rule for types such as `str` that yield their own type. The one-level rule has a predictable result type and permits repeated calls where useful.

## Compatibility

The prelude name can make a previously unresolved call valid. A user declaration, a nearer local or a receiver method retains its priority. A callable field remains available in dot form. Adding a same-package file introduces no free function into another file's scope without a corresponding import. No syntax, calling convention or binary format changes.

## Verification

Compare with nested comprehensions. Cover empty groups, one-level depth, UTF-8, octet snapshots, ranges, tuple fields, dictionary projections, sorted sets, aliases, typed callbacks and effects. Check static and changing group widths at their exact size limits. Compare package order, error spans and earlier binaries. Release a host reference to the outer list and invoke closures kept by the collected list after garbage collection.

## Open questions

A combined mapping and flattening operation would need to specify callback result types and when the callback stops on a size error.

## Decision and evidence

Use a single level of iteration so a program can collect the groups it wants and retain any inner structure. See the [parcel manifest](../examples/parcels.goo) and [execution tests](../tests/conformance/flatten.rs) for examples. The [checker tests](../tests/check.rs) verify one list and no outer tuple allocation for a direct zip. The [host fixture](../tests/fixtures/flatten.goo) covers compact inputs and the lifetime of stored entries.

A prototype preserved all 12,149 successful programs in a 102,784-program comparison and accepted 1,560 more. The first version checked tuple fields too early for `let ids: [int] = ([1], [], [2]).flatten();`. Applying the result type before checking agreement fixed this case. The updated prototype passed 32,000 generated cases on each of the five hosts.
