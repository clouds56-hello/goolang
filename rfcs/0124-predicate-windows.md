# RFC 0124 · Taking and dropping a leading run

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Direct queries](0036-direct-queries.md), [Sequence windows](0039-sequence-windows.md), [Callback context](0046-callback-context.md), [Uniform calls](0083-uniform-calls.md)

## Problem

An instrument reports measurements in order. A reader wants the measurements before the first zero and another wants everything starting at that zero. A filter keeps later positive readings too, so it cannot identify the start of the second part. Searching for the boundary by hand works, but it requires handling the case where every item passes.

## Guide

```rust
fn main() {
  let temps = [6, 4, 0, 3, 1];
  println(temps.take_while(x => x > 0));
  println(drop_while(temps, x => x > 0));
  println(temps.filter(x => x > 0));
}
```

```text
[6, 4]
[0, 3, 1]
[6, 4, 3, 1]
```

`take_while` keeps the initial positive readings. `drop_while` starts with the first nonpositive reading and keeps everything after it. `filter` tests the whole input and selects positives wherever they occur.

Writing `temps.take_while(2)` is an error. Use `temps.take(2)` for a count. Supply a function returning `bool` to test a condition, as in `temps.take_while(n => n < 2)`. You can use `temps.drop_while(bool)` to skip an initial run of truthy values.

## Rules

- Add `take_while(xs, pred)` and `drop_while(xs, pred)` to the prelude. Accept the equivalent spellings `xs.take_while(pred)` and `xs.drop_while(pred)`. Keep ordinary receiver priority, lexical lookup, imports and qualified calls. A typed reference can select either prelude function.
- For an iterable of `T` require `pred: (T) => bool` and return `[T]`. A result type or a predicate input can supply a missing item type. Reject `[].take_while(bool)` without more information. For example, `let ids: [int] = [].take_while(bool);` supplies the missing type.
- Evaluate the input and then the predicate expression, once each. Use the input snapshot. On empty input return an empty list without invoking the predicate. Otherwise start at the first row and test rows in iteration order until one returns false or the traversal ends. Propagate failures in the calls that actually run.
- Let `k` be the number of consecutive true answers at the start. `take_while` returns the first `k` items. `drop_while` skips those `k` items. Include the first false item in the suffix and never test any later item. When all items pass, the prefix contains every item and the suffix is empty. When the first item fails, the prefix is empty and the suffix contains every item.
- Each call finds its own boundary before a subsequent operation begins, even if that operation asks only for a length, a first item or an empty page. Calling both functions tests the run twice. To reuse one boundary, take the length of the prefix and pass it to `drop` on the original input.
- Preserve the iteration order of `for`, including Unicode scalars, binary octets, dictionary keys, set members, matching tuple fields and rows of `zip` and `enumerate`. A prior reversal, stride or window determines which row comes first. A subsequent operation sees only the selected interval.
- A saved result is an ordinary list with the selected items. A direct consumer may keep the input and the selected bounds without allocating that list. It can read the selected items again without re-evaluating the input expression or the predicate. Both targets keep referenced values alive while the list is reachable.

## Alternatives and costs

`position` with an inverted predicate can find the first failure. It needs a fallback for an all-true input. Using that position for both `take` and `drop` is useful when a program needs both parts and wants to call the predicate only once. A combined split would need to specify when each half becomes a list. These operations compose independently with existing windows and direct consumers.

Computing the boundary up front can read more items than a later consumer needs. It gives calls a predictable order and lets consumers use the exact length. A saved prefix may revisit the source rows after testing them.

## Compatibility

Existing declarations, aliases, local bindings, receiver methods and callable fields keep their usual priority. Calls with previously unresolved names may now select the prelude or report argument errors. Qualify or import a function from a sibling file. The grammar and host representations stay unchanged.

## Verification

Run the guide and an example where a comment after the first data line must stay in the output. Exercise the empty and all-true cases, false at the first and last item, visible effects, early exits and failures. Compare saved values with direct windows, including reversed, sampled and zipped text. Check the largest compact ranges without collecting the discarded portion. Verify lexical scope, package ordering, earlier query behavior and retained views and closures across host collection.

## Open questions

A combined operation could return both halves with one set of predicate calls. Its result types and storage costs can be considered separately.

## Decision and evidence

Adopt the first failure as a shared boundary rule for the two operations. The [implementation](../src/check/calls/windows.rs) uses the ordinary traversal loop and then the same projections as `take` and `drop`. The [instrument readings example](../examples/preamble.goo) keeps later comments in their original positions.

The [execution tests](../tests/conformance/predicate_windows.rs) cover callback order, failure, snapshots and compact ranges. In 38,400 generated calls all 2,046 existing successes retained identical binaries and 3,316 additional calls compiled. On five hosts, 32,000 inputs per host checked [retained entries](../tests/fixtures/predicate_windows.goo), nested operations and string boundaries. A separate comparison included four million matching items and a suffix of a range with 2,147,483,647 rows.
