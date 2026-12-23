# RFC 0304 · Capturing runtime exceptions

**Status** Implemented
**Opened** 2026-12-23
**Related work** [Macros](0152-compile-time-macros.md), [failure propagation](0299-failure-propagation.md), [context outcomes](0301-context-outcomes.md), [CPython propagation](0302-python-result-propagation.md), [SSA control flow](0303-ssa-mir.md)

## Problem

A successful dictionary lookup should produce its value directly. A
missing key can still raise an exception. The same issue arises with
division, parsing and calls into Python. A caller needs a way to recover
locally, including from exceptions raised while evaluating arguments.

## Guide

This [reader](../site/examples/exceptions.goo) handles missing settings
and malformed integers separately. Its caller can continue when one
setting fails.

```rust
fn read(settings: dict<str, str>, key: str) -> Result<int, KeyError | ValueError> {
  int(settings[key]).#try(KeyError | ValueError)
}

fn main() {
  let settings = {"size": "16", "count": "many"};
  for key in ["size", "count", "port"] {
    match read(settings, key) {
      Result::Ok(n) => println(key, n),
      Result::Err(_: KeyError) => println(key, "missing"),
      Result::Err(_: ValueError) => println(key, "invalid"),
    }
  }
}
```

```text
size 16
count invalid
port missing
```

`#try(int(settings[key]), ValueError)` handles a malformed integer.
A missing key still escapes. Include `KeyError` to handle both, as
above. `#try(expr, str)` is invalid because `str` is a value type
outside the exception hierarchy. To convert an error to text, use
`expr.#try().map_err(e => e.message)`.

## Rules

- `#try(expr)` and `expr.#try()` have type `Result<T, Exception>`
  when `expr` has type `T`. With a filter `F`, `#try(expr, F)` and
  `expr.#try(F)` have type `Result<T, F>`. The macro and exception
  types are available through the prelude and `std::core`. Lexical
  macro lookup and explicit qualification work as usual.
- Evaluate the entire operand once inside the protected region. This
  includes the receiver, arguments and any nested calls. Earlier effects
  remain visible. The region creates no closure. `return`, `break`,
  `continue` and checked propagation with `!` keep their original targets.
- On ordinary completion return `Result::Ok(value)`. On a matching
  runtime exception return `Result::Err(error)`. An unmatched exception
  continues to the nearest enclosing handler. An error in code following
  the capture, such as a `map` callback, is outside its protection.
- A filter names one exception class or a union of classes, directly
  or through an alias. A class includes its subclasses. A filter listing
  a class together with its subclass is redundant and rejected.
  `Exception` includes Python user-defined exceptions. Interrupts such as
  `KeyboardInterrupt` and `SystemExit` bypass capture.
- `e.name` reports the actual class name. `e.message` and `str(e)`
  format the error on demand. These operations also work directly on
  unions of exception classes. On Python hosts the captured value keeps
  the original exception object, including its cause and traceback.
  Portable targets keep the class and use a short message for that class.
  Test an exception with `is` or a typed pattern. An open class needs a
  fallback arm when matching individual subclasses.
- Ordinary arithmetic, indexing, assertions and conversions keep their
  existing success types. A `Result` return type describes checked
  failures. Other runtime exceptions can still escape the function.

### Two ways for a read to fail

Suppose `read(path)` returns `Result<T, E>` and may raise `F`.
The type of `#try(read(path), F)` is `Result<Result<T, E>, F>`.

| What happened | Captured value |
| --- | --- |
| Returned `Ok(x)` | `Ok(Ok(x))` |
| Returned `Err(e)` | `Ok(Err(e))` |
| Raised a matching exception `f` | `Err(f)` |

This distinction holds even when `E` and `F` are identical. Call
`.flatten()` to remove one layer and merge the error types explicitly.
In `#try(read(path)!)!` the inner `!` propagates a checked failure,
and the outer `!` propagates a captured exception as a checked failure.
An immediate `!` can use a direct edge to the enclosing failure
destination. A saved result may instead be examined, passed or stored.

For example, if `E` is `str | ValueError` and `F` is `ValueError`,
`.flatten()` returns `Result<T, str | ValueError>`. A generic helper
can use the same error parameter for both layers. Forming a union of
two independent error parameters still requires
[concrete alternatives](../docs/language.md#generic-aliases).

### Target behavior

CPython matches real exception classes. The private transfer used for
checked returns stays outside `Exception`. Native Python extensions
also carry the original host object. Exporting a checked error whose
payload is an exception raises that object for the Python caller.

Standalone native code and Wasm classify recoverable operations, including
zero division, missing keys, invalid indexes, malformed integer input and
failed assertions. Wasm uses a private exception tag when the program
contains a handler or cleanup. The host still sees a trap for an uncaught
portable exception. Fatal traps, exhausted memory and arbitrary foreign
host failures have no recovery guarantee.

## Alternatives and costs

Changing every partial operation to return a `Result` would put checked
handling on every successful lookup. A callback creates a new lexical
boundary and changes the meaning of an early return. Inline protection
preserves local control flow, at the cost of handler metadata, an unwind
path and additional checks around instructions that would otherwise trap.

## Compatibility

Existing expressions retain their success types. The explicit Python
callback API `PyObject::attempt` remains available. Native extensions
now report specific built-in exceptions for recoverable Goo operations.
Rebuild portable artifacts with the matching evaluator ABI.

## Verification

Run the guide and the [cross-target tests](../tests/conformance/exceptions.rs).
Check [Python object identity and interrupts](../tests/cli/exceptions.rs),
[bytecode allocation](../tests/cli/python_raises.rs) and
[invalid filters](../tests/macros.rs).

## Decision and evidence

The design review chose an explicit capture boundary and explicit
flattening. The [checker](../src/check/exceptions.rs) emits separate
success and exception paths. The [MIR](0303-ssa-mir.md) retains the
filter and the enclosing unwind edge. The [shared class definitions](../runtime/src/exception.rs)
give portable failures and host filters the same hierarchy.
