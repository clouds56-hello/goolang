# RFC 0041 · Mapping and chaining Option and Result

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Generic data](0004-generic-data.md), [context from a union](0028-union-context.md), [defaults and conversions](0040-option-result-defaults.md)

## Problem

A successful lookup often needs another lookup or a check that can fail. Nesting matches makes the order of those steps harder to read. A caller may also want to change the explanation of a failure without touching successful data.

## Guide

```rust
type Checked<T> = Result<T, str>;

fn score(n: i32) -> Checked<i32> {
  if n > 100 { Checked::Err("above 100") } else { Checked::Ok(n) }
}

fn report(rows: [[i32]], i: i32) -> str {
  rows.get(i)
    .and_then(row => row.first())
    .filter(n => n >= 0)
    .ok_or("no score")
    .and_then(score)
    .map(n => f"{n}%")
    .map_err(message => f"row {i} — {message}")
    .unwrap_or_else(message => message)
}

fn main() {
  let rows = [[85], [], [-1], [101]];
  for i in 0..rows.len() {
    println(report(rows, i));
  }
  let reserve = [70];
  println(rows[1].first().or_else(() => reserve.first()));
}
```

This prints

```text
85%
row 1 — no score
row 2 — no score
row 3 — above 100
70
```

Use `row.first().map(n => n + 1)` when the callback returns an ordinary number. Writing `row.first().and_then(n => n + 1)` fails because this callback must return an option. Use `and_then` for an operation like `rows.get(i).and_then(row => row.first())` to keep a single layer of optionality.

## Rules

| Input | Operation and callback | Output | Invoke on |
| --- | --- | --- | --- |
| `Option<T>` | `map((T) => U)` | `Option<U>` | `Some` |
| `Result<T, E>` | `map((T) => U)` | `Result<U, E>` | `Ok` |
| `Result<T, E>` | `map_err((E) => F)` | `Result<T, F>` | `Err` |
| `Option<T>` | `filter((T) => bool)` | `Option<T>` | `Some` |
| `Option<T>` | `and_then((T) => Option<U>)` | `Option<U>` | `Some` |
| `Result<T, E>` | `and_then((T) => Result<U, E>)` | `Result<U, E>` | `Ok` |
| `Option<T>` | `or_else(() => Option<T>)` | `Option<T>` | `None` |
| `Result<T, E>` | `or_else((E) => Result<T, F>)` | `Result<T, F>` | `Err` |

- Evaluate the receiver, then the function expression, exactly once. Capture values at the ordinary point of function creation. Test the variant before reading a payload or invoking the function. The untouched branch retains its original value. Each stage finishes before the next function expression runs.
- `map` and `map_err` wrap the callback result in the same variant. Results can nest. Repeated nullable types flatten, so mapping an option to a nullable value gives a single nullable value. `and_then` and `or_else` forward the callback result directly. `filter` keeps a present item when the predicate is true and returns a missing option otherwise. A failed predicate cannot invent a result error.
- Check the complete callback type even on a branch that cannot be taken. For results, `and_then` preserves the error type and `or_else` preserves the success type. Transparent aliases follow the same rules.
- A compatible expected type gives context to a lambda's output. The receiver normally supplies the callback parameter type. For `None`, `()` and `Option::None` a callback annotation or named function can supply the missing type. For example, `None.map((n: i32) => n + 1)` yields `None` and `None.or_else(() => Some(7))` yields `7`.
- An explicit `return` or postfix `!` exits the lambda. A callback with no declared or contextual result that uses `!` infers a `Result` under [RFC 0299](0299-failure-propagation.md).
- Use free calls or methods. Keep existing package functions, overloads, local variables and callable fields. For iterable inputs, `map` and `filter` retain their list operations.
- For `Result<Result<T, E>, F>`, `flatten()` reads the receiver once
  and returns `Result<T, E | F>`. Forward an inner success, an inner
  failure or the outer failure, widening only the active payload.
  Merge duplicate error types and retain deeper nesting. A generic
  function can flatten `Result<Result<T, E>, E>` with a shared error
  parameter. Merging different errors follows the
  [ordinary union rules](../docs/language.md#generic-aliases) and
  requires concrete alternatives. The
  [iterable operation](0129-flatten.md) keeps its module and behavior.

## Alternatives and costs

A match can handle several payload fields or change both branches at once. These methods cover the common case of transforming just one branch. Dedicated syntax for chaining would introduce new precedence and inference rules. The named operations reuse existing function values, including the cost of creating a closure for a branch that can be skipped.

## Compatibility

There are no new keywords or host types. Both targets reuse ordinary enum tags, payloads and garbage collection. Existing list processing and `!` propagation keep their behavior.

## Verification

Run the guide and the decimal package on both targets. Check all variants against equivalent matches, including false predicates, empty payloads, changing error types, nested options and failed callbacks on inactive branches. Trace receiver, callback factory and callback effects. Exercise contextual literals, union members, named functions, generics, aliases and imports. Check wrong receiver, arity and return types. Compare retained native values, package permutations and clean and optimized builds.

## Decision and evidence

Explicit flattening lets a caller retain the source of a failure until
it chooses to merge the two layers. The [result tests](../tests/conformance/result_returns.rs)
cover overlapping unions, repeated types and generic helpers.

Keep the two kinds of transformation explicit. `map` can produce a nested result. `and_then` forwards an already wrapped value. The [execution tests](../tests/conformance/outcomes.rs) compare chains with handwritten matches over 1,001 inputs and cover expression order, conditional invocation, callback propagation and literal types through call chains. The [checker tests](../tests/check.rs) reject incompatible errors, successes, predicates and callback arities.

The [decimal package](../examples/decimal/src/main.goo) and its [tests](../examples/decimal/src/tests.goo) show converting either branch to text. The [host fixture](../tests/fixtures/outcomes.goo) returns 20,000 results carrying strings or integer errors. The [Wasm checks](../tests/wasm.rs) count the retained allocations before and after release. The [Python checks](../tests/python.rs) verify each native tuple after collection.
