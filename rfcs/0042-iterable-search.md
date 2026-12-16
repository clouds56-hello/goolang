# RFC 0042 · Searching and projecting iterable values

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Traversal](0030-enumerate-zip.md), [direct queries](0036-direct-queries.md), [sequence windows](0039-sequence-windows.md), [option chains](0041-outcome-chains.md)

## Problem

Finding the first item with a property should stop as soon as the answer is available. A lookup can also produce a useful value while determining whether an item qualifies. Repeating the lookup can double its cost and effects. Building a temporary list for every search is especially expensive on a large range or zip.

## Guide

```rust
fn main() {
  let scores = {"Ada": 0, "Bo": 95, "Cy": 80};
  let guests = ["Di", "Ada", "Bo", "Ez"];
  println(guests.find_first(name => name in scores));
  println(guests.position(name => name in scores));
  println(guests.find_map(name => scores.get(name)));
  println(guests.filter_map(name => scores.get(name)));
  let winner = guests.find_map(name => scores.get(name).filter(n => n > 90));
  println(winner.unwrap_or(0));
  println(guests.reversed().position(name => name == "Di"));
  println("café".find("é"), "café".find_first(ch => ch == "é"));
}
```

This prints

```text
Option::Some("Ada")
Option::Some(1)
Option::Some(0)
[0, 95]
95
Option::Some(3)
3 Option::Some("é")
```

`guests.find_map(name => name in scores)` fails because the callback returns a boolean. Use `find_first` to keep the name. Use `find_map` with `scores.get(name)` to keep the score.

## Rules

| Call over items of type `T` | Callback | Output | Stop |
| --- | --- | --- | --- |
| `find_first(xs, keep)` | `(T) => bool` | `Option<T>` | First true predicate |
| `position(xs, keep)` | `(T) => bool` | `Option<i32>` | First true predicate |
| `find_map(xs, project)` | `(T) => Option<U>` | `Option<U>` | First `Some` |
| `filter_map(xs, project)` | `(T) => Option<U>` | `[U]` | End of input |

- Use ordinary functions, pipes or methods. Iteration order and element types match a `for` loop. A dictionary supplies keys. Use `items()` for key and value pairs. A string supplies Unicode scalars as strings. Binary inputs supply octets as `i32` values.
- Evaluate the input, then the expression producing the callback, once each. Do this even for an empty input. Invoke the callback once per visited item, in order. A direct traversal can stop without producing or saving later rows. A saved list or a call such as `map` has already completed its own effects before a search begins.
- A search with no match returns `Option::None`. `position` counts from zero in the current traversal. Slicing, reversing and dropping rows change those positions. An existing enumeration keeps its own labels.
- An optional projection tests the variant. It keeps `Some(false)`, `Some(0)` and `Some(None)`. It removes exactly one option layer when writing a list. Returning a `Result` directly is an error. Call `ok()` to explicitly discard an error.
- An expected option or list type can supply the output type of the projection. A callback with a known parameter type can supply context for a list literal, including an empty or nested list. The four new operations share this rule with `map`, `filter`, `any` and `all`. It can propagate through a direct traversal such as `zip`. `find_first` and `filter` can also infer the input element from their result type. `map` applies its expected list element type to a lambda's result. Use explicit types when the element or output is still ambiguous.
- Functions declared in the package, imports, local functions and callable fields retain their precedence. Text and binary `find` still search for patterns and return an index or `-1`. `find_first` takes a predicate on every iterable type.

## Alternatives and costs

Overloading `find` would make the result type of a text search depend on the second argument and could change diagnostics for existing calls. A dedicated name permits the same predicate operation for text and other collections. A comprehension with a conditional binding can already collect selected results. `filter_map` also accepts an existing function or a callback supplied by the caller.

## Compatibility

The operations use existing function types, options, lists and host representations. No new names are reserved. Added context can make more empty lists and callback results inferable. Fully typed values retain their declared types.

## Verification

Run the guide on both targets. Compare search results, positions, selected values and ordering with ordinary loops. Check skipped faults, callbacks with side effects, empty and false values, captures, typed empties, shadowing, errors and aliases. Include large direct traversals, Unicode, windows, dictionaries and sets. Check retained values and bounded memory in the Wasm hosts, native CPython representations and stable package artifacts.

## Decision and evidence

Keep pattern search separate from predicate search. Reuse the existing traversal index and option layout. The [execution tests](../tests/conformance/search.rs) check stopping points and failures, selected false and empty values, callback captures, type context, callable fields and ordinary text search. The [Python tests](../tests/python.rs) compare positions and kept rows with native iteration. The [Wasm tests](../tests/wasm.rs) search a reversed zip of two maximal ranges under a memory bound and retain 20,000 projected rows across collection. The [settings example](../examples/settings.goo) resolves keys in source order.
