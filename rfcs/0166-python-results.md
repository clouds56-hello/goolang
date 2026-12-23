# RFC 0166 · Recoverable Python calls

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Typed Python bindings](0165-typed-python-bindings.md), [Python contexts](0148-python-contexts.md), [recoverable errors](0004-generic-data.md)

## Problem

An import tool expects a few invalid records. A Python decoder signals a
bad record by raising an exception. A Python context manager can suppress
the failure, but Goo then has no value to inspect, attach to a diagnostic
or propagate with `!`. A blanket catch would also hide attempts to stop a
long training job.

## Guide

Give a Python binding a `Result` return type to handle each call in Goo.
Run this file with `goo run file.goo -t python` or `goo run file.goo -t native`
on a Linux host with the matching CPython development files.

```rust
use python::builtins as py;
use python::PyObject;

fn parse(text: str) -> Result<int, PyObject> = py::int;

fn twice(text: str) -> Result<int, PyObject> {
  let n = parse(text)!;
  Result::Ok(2n * n)
}

fn main() {
  for text in ["21", "oops", "3"] {
    match twice(text) {
      Result::Ok(n) => println(n),
      Result::Err(error) => println(str(py::type(error).__name__)),
    }
  }
}
```

```text
42
ValueError
6
```

The declaration `fn parse(text: str) -> Result<int, str> = py::int;`
is invalid. Use `PyObject` for the error. Convert it to text with
`str(error)` in a Goo wrapper when the caller only needs a message.

## Rules

- Extend the result of a [typed Python binding](0165-typed-python-bindings.md)
  to accept `Result<T, PyObject>`, including through aliases. The type
  must be Goo's ordinary `Result`. The success type `T` can be any
  supported direct binding result, including `PyObject`, `None` and `()`.
  Nested results and other unsupported success types are invalid.
- The contract belongs to the declaration. Calling it by name, through
  a function value, a lexical uniform call or an overload selects the
  same behavior. No Python type or callable is loaded during checking.
- Evaluate explicit arguments and Goo defaults as usual, before the
  binding runs. Errors in that work remain outside the recovery
  boundary. So do imports when the artifact loads. A selected member
  such as `py::int` is looked up on each call inside the boundary.
- Protect the member lookup, conversion of the already evaluated inputs
  for Python, the call and the checked return. On success return
  `Result::Ok(value)`. For `()` and `None` check that Python returned
  `None`. To discard an arbitrary success use `.map(_ => ())` on a
  `Result<PyObject, PyObject>`.
- An exception matching Python's `except Exception` becomes
  `Result::Err(error)` with the original exception object as a
  `PyObject`. This includes Python exceptions raised by the exact return
  and size checks. Preserve identity, traceback, cause and context.
  Do not call user conversions, stringify the exception or inspect a
  spoofable `__class__` attribute.
- Propagate other `BaseException` instances such as `KeyboardInterrupt`,
  `SystemExit` and `GeneratorExit`. Match an exception group as a whole.
  Never split a group. A normal Goo trap outside the call keeps its
  existing behavior.
- A surrounding `with` sees a normal return for an `Err`. It can still
  handle a propagated exception. Restore the caller's handled exception
  state after both success and failure. The captured object follows
  ordinary GC and `PyObject` rules.
- Existing target restrictions apply. The package requires a Python
  host. A native extension can handle a result internally and expose an
  ordinary supported return type. This RFC adds no public native ABI
  for Goo enums.

## Alternatives and costs

A general try expression can cover dynamic Python calls and entire
blocks of Goo. It also needs rules about which Goo failures count as
recoverable across hosts. A binding gives a small, predictable
boundary, works with the existing result operators and retains the
error object. Its cost is an explicit signature at each recoverable
entry point and exception handling machinery for those bindings.

## Compatibility

Earlier direct return declarations, handwritten wrappers and dynamic
Python calls keep their raising behavior. This accepts a previously
rejected result type for a Python declaration. Portable programs retain
their existing representation of `Result` and target support. Rust
visitors over the compiler's public intermediate representation must
account for [`Inst::Catch`](0304-runtime-exceptions.md), including its
filter, body, error slot and handler.

## Verification

Run the guide and a record-processing example on CPython 3.12, 3.13 and
3.14 and native Linux. Test ordinary returns, unit and `None`, missing
members, argument and default errors, casts, overflow, Python exceptions,
cleanup, interrupts, exception groups, state restoration and repeated
calls. Test reentry, GC and identity with bytecode and native extensions.
Check invalid declarations and compare reordered applications and tests.
Rebuild existing examples and run the full regression suites.

## Open questions

An adapter for a dynamic Python call, explicit rethrow and typed
exception filters can be considered independently.

## Decision and evidence

Adopted for callers that want to inspect or propagate a Python failure
with Goo's existing `Result` operations. The [checker](../src/check/python.rs)
wraps only the binding's work. The [bytecode handler](../src/python/emit/contexts.rs)
matches the exception class directly. The [native host](../src/native/contexts.c)
keeps the exception while it releases temporaries and restores the
previous error boundary.

The [record inspector](../workloads/inspect_records.goo) counts 41
normalized UTF-8 bytes in the sample shard. The
[execution tests](../tests/cli/python_bindings.rs) check that valid
records after malformed JSON, missing keys, incorrect types and
unencodable text still contribute to the total. The
[extension and bytecode fixture](../tests/fixtures/python_results.py)
checks identity, reentry, interrupts, exception groups, live exception
state, suppression and collection on CPython 3.12 through 3.14.
The [order tests](../tests/order.rs) compare application and test
binaries, including native Linux. Both compiler profiles reproduced
the earlier 545 portable example artifacts.
