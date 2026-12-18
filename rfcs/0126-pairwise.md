# RFC 0126 · Adjacent pairs

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Zip](0030-enumerate-zip.md), [Reversed traversal](0035-reversed.md), [Sequence windows](0039-sequence-windows.md), [Sampling](0076-step-by.md), [Uniform calls](0083-uniform-calls.md), [Tuple arguments](0125-tuple-arguments.md)

## Problem

The [walking route](../examples/coordinates.goo) measures each leg by pairing consecutive stops. Writing `route.zip(route.drop(1))` works for a stored list. Substituting `read_route()` for both occurrences evaluates the call twice. A calculated route should only run once, including when the consumer stops early.

## Guide

```rust
fn change(before: i32, after: i32) -> i32 { after - before }

fn main() {
  let heights = [4, 9, 7, 11];
  println(heights.pairwise());
  println(pairwise(heights).map(pair => change(...pair)));
  println([4].pairwise());
}
```

```text
[(4, 9), (9, 7), (7, 11)]
[5, -2, 4]
[]
```

A stop finishes one leg and starts the next. A single stop gives no legs. Writing `heights.pairwise(2)` is an error. The width is always two. To measure between every other reading, write `heights.step_by(2).pairwise()`. To keep alternate legs from the original track, write `heights.pairwise().step_by(2)`.

## Rules

- Add `pairwise(xs)` to the lexical prelude. The uniform spelling is `xs.pairwise()`. Use the same lookup, method priority, callback rules and diagnostics as other traversal functions. The built-in takes one positional iterable. A typed reference such as `let neighbors: ([int]) => [(int, int)] = pairwise;` is valid.
- Given an iterable of `T`, return `[(T, T)]`. A source of length `n` supplies `max(n - 1, 0)` rows. Row `i` contains the values at positions `i` and `i + 1` in the source traversal. Each step advances by one. Empty inputs and singletons yield no pairs.
- Use normal iteration order and element types. Strings yield Unicode scalars as strings. A binary buffer or view supplies integer octets. Dictionaries supply keys. A tuple used as the source requires a common field type. A tuple used as an element stays one field of the pair.
- An expected pair list with matching field types can supply the element type of an empty input or a literal. A previously stored sequence keeps its type. The expanded output type must fit the ordinary type limit even in a direct traversal.
- Evaluate the input once. Apply preceding reversals, windows and strides before pairing. A following reversal changes row order and preserves the order inside each row. For `[1, 2, 3]`, reversing first starts with `(3, 2)`. Pairing first and then reversing starts with `(2, 3)`.
- A saved result uses the same list of tuples and allocation rules as `zip`. Pair fields retain references to the original element objects. A direct loop, comprehension, lookup or traversal can read projected positions without storing the pair list. A direct length or endpoint query works on a compact range larger than a materialized list.

## Alternatives and costs

An explicit zip of two views also expresses the operation and remains useful with different sources. Pairwise iteration names the overlap directly, as in Python's `itertools.pairwise`. A general window size would require a separate choice between dynamically sized rows and fixed tuple types.

Two projections read a shared interior item in each neighboring row. Each text projection needs its own cursor. This keeps scalar traversal linear in the input and lets an indexed query reach its pair directly. A rolling buffer would need additional handling for reverse, stride and indexed reads.

## Compatibility

No new syntax, reserved word or host layout is required. Existing methods, callable fields, declarations and local bindings named `pairwise` retain their lookup rules. Previously unresolved calls can resolve to the new prelude operation. A same-package function in another file still needs a path or an import.

## Verification

Compare both spellings with an independent adjacent-index calculation on CPython and Wasm. Check equal and repeated elements, byte views, dictionaries, tuple elements, Unicode, empty and huge inputs, nested projections, closure retention, type limits and package order. Inspect the intermediate code for length queries and direct loops.

## Open questions

Grouping into disjoint chunks and collecting wider overlapping windows have different final-row rules. They can be considered separately.

## Decision and evidence

Keep the original input and use two positions in its traversal. The [walking route](../examples/coordinates.goo) now reads the route once. The [elevation example](../examples/elevation.goo) selects only uphill segments with a comprehension.

The [checker tests](../tests/check.rs) verify that a direct count or destructuring loop needs just one range. The [execution tests](../tests/conformance/pairwise.rs) cover composition, lexical resolution and evaluation order. The [host fixture](../tests/fixtures/pairwise.goo) exercises retained entries on both targets.

An initial prototype built a second range to shift the right position. Using a logical offset removes that allocation and the range index read in a length query. In 38,400 generated calls all 4,042 existing successes retained identical binaries and 1,582 additional calls compiled.
