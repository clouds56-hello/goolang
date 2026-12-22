# RFC 0040 · Option and Result defaults

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Generic data and errors](0004-generic-data.md), [conditional bindings](0017-conditional-bindings.md), [related literals](0029-related-literals.md), [endpoints](0039-sequence-windows.md)

## Problem

A lookup returns an option. Many callers need a default, a boolean test or a useful error to propagate with `!`. Writing a match for each conversion can obscure the code that consumes the value. A missing item and a stored `None` both produce `None`. Use membership to distinguish dictionary entries.

## Guide

```rust
type Checked<T> = Result<T, str>;

fn greeting(names: [str]) -> Checked<str> {
  let name = names.first().ok_or("missing name")!;
  Checked::Ok(f"Hello, {name}")
}

fn main() {
  let names = ["Ada", "海"];
  println(names.first().unwrap_or("guest"));
  println(names.get(4).unwrap_or_else(() => "guest"));
  for people in [names, []] {
    let result = greeting(people);
    println(result.is_ok(), result.unwrap_or_else(e => f"Error — {e}"));
    println(result.ok(), result.err());
  }
  println([None].first().is_some(), names.get(9).is_none());
}
```

This prints

```text
Ada
guest
true Hello, Ada
Hello, Ada None
false Error — missing name
None missing name
false true
```

`names.first().unwrap_or(0)` fails because the fallback must be a `str`. Use `unwrap_or("guest")` for a value that is already available. Use `unwrap_or_else(() => lookup_guest())` when the call should happen only for a missing item.

## Rules

| Receiver | Operation | Result |
| --- | --- | --- |
| `Option<T>` or `PyObject` | `is_some()` or `is_none()` | `bool` testing presence or absence |
| `Result<T, E>` | `is_ok()` or `is_err()` | `bool` testing the indicated variant |
| Either | `unwrap_or(value)` | The success payload or the supplied `T` |
| `Option<T>` | `unwrap_or_else(make)` | The payload or the result of `make()` of type `T` |
| `Result<T, E>` | `unwrap_or_else(recover)` | The payload or the result of `recover(error)` of type `T` |
| `Option<T>` | `ok_or(error)` or `ok_or_else(make_error)` | `Result<T, E>` with the success or the supplied or computed error |
| `Result<T, E>` | `ok()` | `Option<T>` containing the success, if any |
| `Result<T, E>` | `err()` | `Option<E>` containing the error, if any |

- These operations apply to nullable values, tagged results and aliases of those types. The presence predicates also accept raw Python objects as specified in [RFC 0298](0298-nullable-values.md). Use function or method syntax. Preserve package functions, local bindings, overloads and callable fields.
- Evaluate the input and then the argument once, in that order. A value argument is eager, even on success. For a callback argument, evaluating the expression that produces the function is also eager. Only invoke the function on the missing or error branch. An option callback takes no arguments. A result recovery callback takes one error. A callback has ordinary capture and return rules.
- Read only the active payload. A missing option, an error and a success with a false or empty value stay distinct. `Option::Some(None)` is `None`. Both `None.is_none()` and `Some(false).is_some()` return `true`.
- The success type supplies context to the fallback. For an incomplete constructor the expected return type or known fallback can supply the missing success type, as in `Option::None.unwrap_or(7)`. An expected `Result<T, E>` supplies context to both sides of `ok_or`. Use a type alias, annotation or explicit type arguments when a type is still unknown.
- Conversions use the nullable union representation for `Option` and the tagged enum representation for `Result`, including generic payloads. Values remain usable after a test or conversion. Error propagation by `!` keeps its existing rules.

## Alternatives and costs

A single defaulting operator could shorten eager calls but would need new rules for precedence, evaluation and error access. Named operations make the choice between a value and a callback explicit. An ordinary match remains useful for inspecting multiple fields, guards or different variants.

## Compatibility

The operations are built-ins under existing name resolution. They add no keywords or host types. These helpers produce ordinary booleans, payloads and enum values on Wasm and CPython.

## Verification

Run the guide on both targets. Check all variants including stored `None`, empty and false payloads, generic aliases, supplied contexts and propagation. Trace input, argument and callback effects, including faults on the unselected branch. Check arity, wrong wrappers, error and success types, aliases across packages, declaration order, callable fields, retained values and the native host layouts.

## Decision and evidence

Use separate names for eager values and lazy callbacks. Keep `!` for propagation and let `ok_or` attach the error at the lookup. [Executable examples](../tests/conformance/outcomes.rs) check both paths, argument order, present false and empty values, failure behavior, alias context and callback inference. The [import tests](../tests/cli/dependencies.rs) and [permutation tests](../tests/order.rs) exercise resolution across files. [CPython](../tests/python.rs) uses native tuples and booleans. The [Wasm tests](../tests/wasm.rs) retain 20,000 alternating outcomes and check that the collector frees them after release.
