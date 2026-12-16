# RFC 0036 · Direct queries over traversals

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Comprehensions](0023-comprehensions.md), [enumerate and zip](0030-enumerate-zip.md), [reversed](0035-reversed.md)

## Problem

A user can stop a loop over a large reversed range after reading one item. Calling `get(0)` should cost a similar amount of work. Building a complete list to get its length also places an avoidable memory limit on composing traversals.

## Guide

```rust
fn main() {
  let ids = range(2147483647);
  println(ids.enumerate().reversed().len());
  println(ids.reversed().get(0), ids.reversed().get(-1));
  println(zip("海🌙", ids.reversed())[1]);
  println(ids.reversed().any(n => n > 100));
  let labels = "abc".enumerate(1).reversed().map(p => f"{p.0}={p.1}");
  println(labels);
}
```

This prints

```text
2147483647
Option::Some(2147483646) Option::None
("🌙", 2147483645)
true
["3=c", "2=b", "1=a"]
```

`zip("a", "bc")[1]` fails at runtime because the zip has only one complete pair. Use `zip("a", "bc").get(1)` to receive `Option::None` instead.

## Rules

- A direct use of `zip`, `enumerate` or `reversed` keeps the result type and order of the corresponding list. Each input expression and any starting index run exactly once in source order, including the inputs of an empty zip. Snapshots preserve earlier values when later arguments assign to a binding.
- `len` uses the number of complete rows. Indexing and `get` evaluate the index after the inputs. Check the signed `i32` index against the logical row count before reading any field. Read only the selected row. An out-of-range index traps with `[]` and returns `Option::None` with `get`. String positions count Unicode scalars.
- `map`, `filter`, `fold`, `any`, `all` and `sum` can consume a direct traversal one row at a time. Evaluate all callback expressions and initial values before reading the first row. Preserve each callback invocation in traversal order. Stop at the first decisive item for `any` or `all`. A filter can grow its output with the retained items. Saved output values, including captured tuples, survive after traversal.
- A user function, overload or callable record field keeps ordinary resolution. Dictionary lookup continues to use a key. A materialized value is a reusable list. In particular, an inner `map` or `filter` runs all its callbacks before passing its result to a second function.
- Use the same checks on both targets. No new iterator or host type is exposed. A large direct query may succeed even when storing the full list would exceed the target memory limit.

## Alternatives and costs

A general lazy iterator would give every chained call an opportunity to stop earlier. That changes the number and order of observable callbacks in existing programs. Restricting direct access to the built-in traversal operations preserves callback semantics. A single indexed string read may still scan the UTF-8 prefix on Wasm.

## Compatibility

The input and result types of existing calls stay the same. Use the form that makes intent clear. Keeping an intermediate list remains useful for repeated access.

## Verification

Compare direct calls with saved small lists over mixed input types and truncated rows. Test negative and past-end indexes, side effects, captures, callable fields, method syntax and pipes. Check the generated instructions and host memory growth for large ranges. Verify examples and package reorderings across all supported runtimes.

## Decision and evidence

Preserve ordinary list semantics and use the known row count to answer direct queries. The [checker tests](../tests/check.rs) verify the absence of row-building loops for length and lookup. The [execution tests](../tests/conformance/traversal.rs) compare saved and direct rows, check callback order and run the example. [Python imports](../tests/python.rs) preserve `IndexError`, and [Wasm calls](../tests/wasm.rs) retain only the returned list while filtering a large range. Both check direct queries at the maximum range length.
