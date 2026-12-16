# RFC 0045 · Stopping iteration on a missing value or an error

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Generic data and propagation](0004-generic-data.md), [direct queries](0036-direct-queries.md), [chaining outcomes](0041-outcome-chains.md), [search and projection](0042-iterable-search.md)

## Problem

Validating a batch of strings often means returning all the converted numbers or reporting the first bad input. `map` runs the converter on every row. `filter_map` drops missing values. A loop with `?` can already stop on failure, but repeatedly appending to an immutable list copies the successful prefix.

## Guide

```rust
type Checked<T> = Result<T, str>;

fn main() {
  let names = ["Ada", "Bo", "Cy"];
  println(names.try_map(score));
  println(names.map(score).try_collect());
  println(total(["Ada", "Cy"]));
  let first: Option<[i32]> = [Option::Some(1), Option::None].try_collect();
  println(first);
}

fn score(name: str) -> Checked<i32> {
  print(f"<{name}>");
  match name {
    "Ada" => Checked::Ok(3),
    "Cy" => Checked::Ok(5),
    _ => Checked::Err(f"missing {name}"),
  }
}

fn total(names: [str]) -> Checked<i32> {
  names |> try_fold(0, (sum, name) => Checked::Ok(sum + score(name)?))
}
```

The program prints

```text
<Ada><Bo>Result::Err("missing Bo")
<Ada><Bo><Cy>Result::Err("missing Bo")
<Ada><Cy>Result::Ok(8)
Option::None
```

The first call stops at Bo. The second builds a list with `map` before `try_collect` can examine it, so the lookup for Cy also runs. The last call treats a missing item as a failure of the whole batch. Use `filter_map` to keep only the present items.

`[1, 2].try_map(n => n * 2)` fails because the callback returns an ordinary number. Use `map` there. A callback that may skip the rest of the batch can return `Option::Some(n * 2)` or `Option::None`.

## Rules

The following table uses `F<T>` for either `Option<T>` or `Result<T, E>` with a fixed error type `E`. `F` is shorthand in this document. No new source-level type is required.

| Expression | Inputs | Result |
| --- | --- | --- |
| `try_map(xs, convert)` | Items of type `T` and `(T) => F<U>` | `F<[U]>` |
| `try_collect(xs)` | Items of type `F<T>` | `F<[T]>` |
| `try_fold(xs, start, step)` | Items of type `T`, a value of type `A` and `(A, T) => F<A>` | `F<A>` |

- These are ordinary built-ins. Each accepts direct, method and pipe syntax. The existing lookup rules for declarations, imports, local bindings and callable fields apply. A transparent alias of a prelude enum works. A user-defined enum with similarly named variants does not qualify.
- Evaluate all argument expressions once from left to right before inspecting any rows. This includes constructing a callback even on an empty input. A list literal and any preceding eager operation finish normally before traversal starts.
- Follow the input's ordinary iteration order. On `Some` or `Ok`, retain the payload and continue. On `None` or `Err`, return that failure immediately with its original error payload. No later step or converter runs. Earlier effects remain visible. A trap remains a trap.
- `try_map` and `try_collect` produce an ordered list inside a single success. Only one layer is unwrapped. If an item is `Some(Option::None)`, the inner missing option is a successful list element. On empty input both operations succeed with an empty list.
- `try_fold` starts with the seed and supplies the current accumulator first. Each successful result becomes the next accumulator. Empty input succeeds with the original seed. The callback must preserve the accumulator type.
- An expected result can supply the wrapper and payload for a callback, input items for `try_collect` and the seed type for `try_fold`. Typed callbacks can supply the element type for an empty list. The checker still validates all callbacks on empty inputs. Use an explicit result annotation when a callback needs context for `?`, `return` or an otherwise undetermined type argument.
- Direct ranges, windows, reversals and composed enumerations or zips can stop without collecting all input rows. The mapping loop grows the result as values arrive. A failure after a few items must work even if the remaining input would exceed the target's memory.
- The operations use the existing list and enum layouts on both backends. An error exits the operation. Use `?` on its result to propagate a failure from the enclosing function.

## Alternatives and costs

Fusing `map(f).try_collect()` would change effects and could suppress a fault in a later call to `f`. A distinct `try_map` makes early stopping explicit. A hand-written loop remains useful when errors should accumulate or the caller needs partial results. The new functions discard a successful prefix on failure.

## Compatibility

The new names are available as built-ins without reserving keywords. Existing declarations keep their precedence. Ordinary `map`, `filter_map` and `fold` keep their behavior.

## Verification

Run the guide and compare with explicit loops on both targets. Cover empty inputs, false and nested values, aliases, callback construction, effects, failures, traps and early propagation. Test contextual typing, invalid declarations and calls, package relocation and shadowing. Check very long direct traversals and retain large successful results and error payloads across collection on the hosts.

## Decision and evidence

Keep the three operations distinct. A callback's effects make the stopping point observable. The checker passes a complete expected function type through a block, a conditional or a match when the operation determines it. A fold can use its initial value to supply the success part of a missing option or a result error.

The [execution suite](../tests/conformance/fallible.rs) checks the guide, traces, callbacks, aliases, traps, nested values and huge ranges. The [checker tests](../tests/check.rs) reject incorrect callbacks and similarly shaped user enums. The [host fixture](../tests/fixtures/fallible.goo) checks native [CPython results](../tests/python.rs) and [Wasm memory](../tests/wasm.rs), including the release of a 20,000-row prefix on error. The [decimal example](../examples/decimal/src/main.goo) uses both `try_fold` and `try_map`.
