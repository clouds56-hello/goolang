# RFC 0301 · Context managers that handle failures

**Status** Implemented
**Opened** 2026-12-22
**Related work** [Goo managers](0150-core-context-managers.md), [protocols](0151-protocol-methods.md), [failure propagation](0299-failure-propagation.md)

## Problem

A manager that closes a stream can do the same work on every exit.
A transaction needs to know if an operation failed. It may recover
from one error, translate another, or fail during commit.

## Guide

```rust
struct Batch {}

impl Batch {
  fn enter(self) {}

  #[protocol(exit)]
  fn finish(self, status: Result<(), i32>) -> Result<(), str> {
    match status {
      Result::Ok(_) => { print("commit "); },
      Result::Err(0) => { print("skip "); },
      Result::Err(code) => Result::Err(f"batch failed ({code})"),
    }
  }
}

fn process(input: Result<i32, i32>) -> Result<str, str> {
  with (Batch {}) {
    let item = input!;
    print(f"{item} ");
  }
  "next"
}

fn main() {
  println(process(Result::Ok(3)));
  println(process(Result::Err(0)));
  println(process(Result::Err(7)));
}
```

```text
3 commit Result::Ok("next")
skip Result::Ok("next")
Result::Err("batch failed (7)")
```

The manager sees `Ok(())` on success. An error skips the rest of the
body. Returning `Ok(())` from `finish` handles the error and resumes
after `with`. A returned `Err` leaves the scope through the next
enclosing handler or the function's result.

## Rules

- Keep `with` a statement. Evaluate and enter each manager once.
  Resolve both hooks at the header using the usual receiver and lexical
  lookup. Only a successful entry schedules an exit. Close inner scopes first.
- A Goo exit accepts `exit(self) -> ()` for unconditional cleanup.
  A status hook has the signature `exit(self, status: S) -> Result<(), F>`
  where `S` is `Result<(), E>` or `Outcome<E>`. These signatures also
  apply to a method named by `#[protocol(exit)]`.
  `E` and `F` may differ. `Err(None)` remains distinct from `Ok(())`.
  A hook returning `bool` is invalid. Return `Ok(())` to suppress a failure.
- Determine `E` from the selected receiver and the hook signature at
  the header. For ordinary overloads, prefer a matching status hook
  over a cleanup-only hook. Reject conflicting input status types.
  Keep the existing rules for trailing defaults and `using` callbacks.
- The final value of a Goo block is discarded on success. A final
  `Result` reports its outer error just like `!`. Binding a result or
  discarding it with a semicolon leaves it as an ordinary value.
- The closest exit accepting a status handles a propagated failure.
  A missing nullable operand contributes `NoneError`. A nested lambda
  has its own propagation boundary. An explicit return of a failure
  also reports it to the manager.
- Evaluate a return or break value before cleanup. An ordinary transfer
  reports success to every scope it leaves. A successful exit lets it
  continue. A new exit error replaces the pending transfer. The manager
  never handles its own failure. If `#try` catches an exception from a
  cleanup during a transfer, the interrupted transfer is canceled. An
  enclosing manager observes how the resumed code finishes.
- The error leaving the outermost manager must fit the function's
  `Result`. Infer that error when the function has no result annotation.
  The manager's input errors stay local.
- For `Result<(), E>`, convert an escaping [runtime exception](0304-runtime-exceptions.md)
  into `Err(error)` only when `E` names a matching class or includes
  one in a union. A `PyObject` arm on a Python host accepts any Python
  `Exception` and receives the original object. An unrelated exception
  skips the hook. A failed transaction must never be reported as successful.
- `Outcome<E>` is an ordinary tagged enum in `std::core` and the prelude.
  `Outcome::Success` reports success, `Outcome::Failure(e)` carries a
  checked failure of type `E` and `Outcome::Exception(e)` carries a
  runtime `Exception`. The last two variants remain distinct even for
  `Outcome<Exception>`. An exit returning `Ok(())` handles either failure.
- An interrupt outside `Exception` bypasses status hooks. Cleanup-only
  hooks still run during unwinding. An exception raised by a hook
  belongs to the enclosing scope.

## Alternatives and costs

Passing `E?` and returning `F?` loses an error whose value is `None`.
Passing the whole success payload couples a manager to the type of
every operation it surrounds. A statement allows suppression without
inventing a replacement value.

## Compatibility

Cleanup-only hooks stay valid. A status hook that formerly received
`Ok(())` while an unrelated Python exception escaped now gets skipped.
Use `Outcome<E>` to observe every recoverable failure or `exit(self)`
for unconditional cleanup. Python managers retain their own
[context protocol](0148-python-contexts.md).

## Verification

Exercise normal completion, replacement errors, suppression, nested
managers, loop transfers, early returns and cleanup on CPython, Wasm
and native. Check the same hooks through lexical lookup and aliases.

## Decision and evidence

The initial review selected a cleanup hook and a tagged status hook so
an error can carry any value. The exception revision added `Outcome<E>`
to separate the two sources of failure without changing the return
type of an exit.

The [checker](../src/check/contexts.rs) resolves the hooks before
introducing the binding. The [transfer logic](../src/check/contexts/transfers.rs)
directs a failure to its nearest handler and postpones outward
transfers until cleanup succeeds. The [conformance tests](../tests/conformance/context_outcomes.rs)
run the guide and cover the exit signatures, nested exits, loop control, callbacks
and generic adapters. [Host tests](../tests/contexts.py) check the
original Python object, traceback, interrupts and an exit that raises.
The [playground example](../site/examples/context_outcomes.goo) shows
the inferred contract and its [HIR](0296-typed-hir.md).
