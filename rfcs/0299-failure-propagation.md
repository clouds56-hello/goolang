# RFC 0299 · Failure propagation and Result returns

**Status** Implemented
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
  println(saved.err()?.message);
  println(saved.is_err(), required(3).unwrap_or(0), read(3).unwrap_or(0));
}
```

```text
checked
x is None
true 4 5
```

`fn bad(x: i32?) -> i32 { x! }` cannot return a failure. Use a nullable
return type or a `Result` with a suitable error type.

## Rules

- Postfix `!` evaluates its operand once and unwraps one success. It
  propagates to the nearest [status hook](0301-context-outcomes.md)
  in the current function or lambda, or to its caller. Prefix `!` remains
  Boolean negation. `!=` and format conversions such as `!r` keep their
  meanings. Write `f"{x!!r}"` to propagate before formatting.
- A missing nullable value propagates `None` into a nullable return,
  or `Result::Err(NoneError { message: "x is None" })` into a compatible
  result for `x!`. To choose a different error use `value.ok_or(error)!`.
  An existing `Result::Err(e)` propagates its error, including the original
  message, into a compatible result. Reject an incompatible error
  instead of dropping it or widening an explicit signature.
  The singleton `None` can itself be propagated. A procedure with
  result `()` cannot report a distinct failure to its caller.
- `NoneError` has one field, `message: str`. The compiler uses the
  operand's source spelling, so `users.get(id)!` reports `users.get(id) is None`
  regardless of the value of `id`. It emits a string constant on the
  failure path. Use `value is None` for an unnamed absence such as `None!`
  or when a short, single-line spelling is unavailable.
- `Result<T, E>` is a tagged enum. In a function returning this type,
  return a matching result unchanged or wrap a success value of type `T`
  in `Result::Ok`. This applies to explicit returns and tail expressions.
  Returning an error requires an explicit `Result::Err`. Ordinary bindings
  and parameters keep the usual enum rules.
- In a function with no result annotation, propagation infers a `Result`
  with the success type and the union of propagated errors. A missing
  value contributes `NoneError`. For a status hook, count only its
  outgoing error. A function with no successful return
  value uses `None` as its success type. A declared return type or a
  callback result supplied by context fixes the contract. A recursive
  dependency between inferred signatures requires an annotation on
  at least one function in the cycle. Tests must handle failures.
- A stored result is an ordinary value, including when success and error
  have the same type. Preserve evaluation order and cleanup. A returned
  failure visits each active Goo exit until handled. A Python exception follows
  exceptional cleanup until a checked boundary captures it.
- Retain checked Python bindings and `PyObject::attempt`. At a Python
  entry point, apply [automatic error translation](0187-python-result-errors.md).
  An unhandled host exception keeps its original
  identity. A backend can optimize propagation only where all effects,
  including exception handling and manager exits, agree.

## Alternatives and costs

Using `?` for propagation makes a chain such as `user?.name` ambiguous
to readers. Using `!` reserves `?` for nullable types and safe access.
A forced unwrap would have different failure behavior. There is no
implicit panic here.

An operand can contain literal arguments. Use `ok_or` to supply a
message suitable for an external caller. Limit embedded snippets to
120 UTF-8 bytes and omit comments, control characters and macro
placeholders to keep errors readable and bound the cost of nested `!`.

## Compatibility

This supersedes the propagation syntax in RFC 0004. Replace `call()?`
with `call()!`, including in chains, guards, defaults and macro bodies.

## Verification

Check return lifting, explicit forwarding, identical success and error
types, nested lambdas, inferred failures, skipped arguments and manager
cleanup across supported targets.

## Decision and evidence

The [return tests](../tests/conformance/result_returns.rs) run the guide,
check which operand failed without repeating a call, and preserve the
message through a wider error union. They also check stored results,
generic forwarding, lambda boundaries and nested cleanup on CPython,
Wasm and native.
[Reordering files](../tests/order.rs) preserves generated programs.
The [Python manager tests](../tests/contexts.py) distinguish normal
cleanup for a captured failure from exceptional cleanup and verify
exception identity and traceback after crossing an export.
