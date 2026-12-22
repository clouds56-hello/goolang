# RFC 0088 · Supplying a fallback to `get`

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Dictionaries and sets](0010-keyed-collections.md), [Direct traversal queries](0036-direct-queries.md), [Uniform calls](0083-uniform-calls.md), [Value search](0085-value-search.md)

## Problem

Counting a first vote needs a value for a missing key. The expression `votes.get(name).unwrap_or(0)` works, but the lookup produces an option only to consume it immediately. A missing stop on a route raises the same question about what to show for an out-of-range position.

## Guide

```rust
fn main() {
  let mut counts: dict<str, i32> = {};
  for name in ["red", "blue", "red"] {
    counts[name] = counts.get(name, 0) + 1;
  }
  println(counts.get("red", 0), get(counts, "green", 0));
  println(counts.get("green"), counts.len());

  let stops = ["Pier", "Bay"];
  println(stops.get(1, "End"), get(stops, 2, "End"));
  println(range(10).reversed().step_by(2).get(3, -1));
}
```

```text
2 0
None 2
Bay End
3
```

A fallback supplies a value for this read. It leaves the dictionary unchanged. One argument after the receiver gives an `Option`. For nullable values use membership to distinguish an absent key from a stored `None`.

If `counts` holds `i32` values, `counts.get("red", "none")` is a type error. Use `counts.get("red", 0)` for a number. To give a missing count a special label, match on `counts.get("red")`.

## Rules

- For `d: dict<K, V>`, `d.get(key, fallback)` takes a `K` and a `V` and returns a `V`. Return the value stored at the key whenever it exists. Zero, `false`, an empty collection and `None` are ordinary values. A missing key returns the fallback. An invalid key, such as NaN, still fails.
- Where an existing `get(i)` selects a position, `get(i, fallback)` takes an `i32` index and a fallback of the element type. Return that element for `0 <= i < len`, otherwise return the fallback. Negative indices remain out of bounds. A text element is one Unicode scalar as a string. A byte is an `i32`. Index a composed traversal by its logical rows.
- Look up `data.get(key, fallback)` and `get(data, key, fallback)` using ordinary uniform call rules. A method on the receiver takes priority, followed by lexical bindings and the prelude. Built-in arguments are positional.
- Evaluate the receiver, key or index, and fallback once, in that order. Evaluate the fallback even on a hit. An early exit skips all later work. A later assignment cannot change a value already read. Check the key and select the result after evaluating the arguments. Only read the matching row when present.
- The stored type supplies context to literals and callbacks in the fallback. An expected result or fallback can supply a missing element type for an empty list. In `dict().get("blue", 0)` the key and fallback supply both missing dictionary types. Preserve the existing type of a nonempty collection. Call spelling leaves these contextual types unchanged.
- Keep the one-argument method and the two-argument free function returning `Option`. For a lazy default, use `d.get(key).unwrap_or_else(() => compute())`. A function used as the explicit fallback is a value, never an implicit call.

## Alternatives and costs

The existing option and its combinators remain useful when the caller needs to distinguish absence or compute a value lazily. A single fallback syntax lets lookup stay a direct operation on either a key or an index. Requiring a common element type makes the result predictable. Use an explicit union element type when several kinds of value are useful.

## Compatibility

This adds an arity to the prelude `get`. Existing methods, fields and lexical functions retain their precedence. The existing required and optional lookups keep their behavior. No new grammar, host representation or backend operation is required.

## Verification

Execute the guide, rejected calls and real examples. Check dictionary order, false values, union tags, closures, read snapshots, eager fallback effects, early exits, invalid keys and huge sampled ranges. Compare direct and saved traversals, both spellings and file permutations. Exercise the host interfaces, both compiler profiles and a fresh build on all five hosts.

## Open questions

Creating many entries with a shared default is a separate dictionary construction operation.

## Decision and evidence

Choose an eager fallback of the element type. The [checker](../src/check/calls/get.rs) resolves the receiver and any lexical override first. If a computed operand supplies a missing collection type, its instructions stay at the written argument position. The [guarded read](../src/check/data.rs) only loads a present entry. It copies the selected result without allocating an intermediate option.

The [execution tests](../tests/conformance/get_default.rs) exercise false values, early exits, eager defaults, NaN checks and the guide. The [package tests](../tests/cli/modules.rs) cover a default expression defined in a dependency, an imported alias captured by a lambda and a method of the same name. The [order checks](../tests/order.rs) compare all application and test formats under file permutations. The [host fixture](../tests/fixtures/get_default.goo) covers sliced views, dictionary layouts, extreme indices and closures retained across collection.

A separate model matched 108,000 lookups on each of five hosts, including 46,111 hits and 61,889 misses. The [vote tally](../examples/tally.goo) uses a missing count of zero for the first vote for each new candidate.
