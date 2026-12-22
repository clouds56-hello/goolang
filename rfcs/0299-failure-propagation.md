# RFC 0299 · Failure propagation and Result returns

**Status** Accepted
**Opened** 2026-12-22
**Related work** [Nullable values](0298-nullable-values.md), [Python results](0166-python-results.md), [Python exception capture](0248-python-attempt.md)

## Problem

A missing value and a reported error can both require a caller to stop
early. The function signature should say which failures can escape.
Callers must still be able to store a failure, run more code and inspect
it later.

## Guide

```rust
fn required(x: i32?) -> Result<i32, NoneError> {
  x! + 1
}

fn read(x: i32?) {
  x! + 2
}

fn main() {
  let saved = required(None);
  println("checked");
  println(saved.is_err(), required(3).unwrap_or(0), read(3).unwrap_or(0));
}
```

```text
checked
true 4 5
```

`fn bad(x: i32?) -> i32 { x! }` cannot return a failure. Use a nullable
return type or a `Result` with a suitable error type.

## Rules

- Postfix `!` evaluates its operand once and unwraps one success. It
  propagates from the innermost function or lambda. Prefix `!` remains
  Boolean negation. `!=` and format conversions such as `!r` keep their
  meanings. Write `f"{x!!r}"` to propagate before formatting.
- A missing nullable value propagates `None` into a nullable return,
  or `Result::Err(NoneError {})` into a compatible result. To choose a
  different error use `value.ok_or(error)!`. An existing `Result::Err(e)`
  propagates its error into a compatible result. Reject an incompatible
  error instead of dropping it or widening an explicit signature.
- `Result<T, E>` is a tagged enum. In a function returning this type,
  return a matching result unchanged or wrap a success value of type `T`
  in `Result::Ok`. This applies to explicit returns and tail expressions.
  Returning an error requires an explicit `Result::Err`. Ordinary bindings
  and parameters keep the usual enum rules.
- In a function with no result annotation, propagation infers a `Result`
  with the success type and the union of propagated errors. A missing
  value contributes `NoneError`. An explicit return type fixes the contract.
- A stored result is an ordinary value, including when success and error
  have the same type. Preserve evaluation order and cleanup. A returned
  failure follows ordinary return cleanup. A Python exception follows
  exceptional cleanup until a checked boundary captures it.
- Retain checked Python bindings, `PyObject::attempt` and
  `#[python(raises)]`. An unhandled host exception keeps its original
  identity. A backend can optimize propagation only where all effects,
  including exception handling and manager exits, agree.

## Alternatives and costs

Using `?` for propagation makes a chain such as `user?.name` ambiguous
to readers. Using `!` reserves `?` for nullable types and safe access.
A forced unwrap would have different failure behavior. There is no
implicit panic here.

## Compatibility

This supersedes the propagation syntax in RFC 0004. Replace `call()?`
with `call()!`, including in chains, guards, defaults and macro bodies.

## Verification

Check return lifting, explicit forwarding, identical success and error
types, nested lambdas, inferred failures, skipped arguments and manager
cleanup across supported targets.

## Decision and evidence

The language discussion retained explicit result values and chose
signature-directed propagation without adding exception syntax to Goo.
