# RFC 0248 · Handle Python exceptions in a Goo operation

**Status** Implemented
**Opened** 2026-12-20
**Related work** [typed bindings](0166-python-results.md), [callbacks](0167-python-callbacks.md), [Python context managers](0148-python-contexts.md), [directory export](0247-llama-directory-export.md)

## Problem

Reading a model can require a Python call with keywords, a dynamic
attribute lookup and a checked conversion. A binding can check a
single named call. For larger operations our loaders have had to
turn a Goo closure into a Python callable and pass it to a second
binding for `operator.call`. That trip through Python also restricts
the types the operation can return.

## Guide

Pass a function with no inputs to `PyObject::attempt`. It runs once
and returns `Ok` with the original Goo value or `Err` with the Python
exception. Here even the custom `Batch` stays in Goo.

```rust
use python::PyObject;
use python::json;
use python::builtins as py;

struct Batch { rows: int, }

fn parse(text: str) -> Result<Batch, PyObject> {
  PyObject::attempt(() => Batch { rows: int(json::loads(text)["rows"]) })
}

fn main() {
  for text in ["{\"rows\":8}", "{}"] {
    match parse(text) {
      Result::Ok(batch) => println(str(batch.rows)),
      Result::Err(error) => println(str(py::type(error).__name__)),
    }
  }
}
```

Expect `8` then `KeyError` on the two Python hosts.
`PyObject::attempt(json::loads(text))` fails type checking. Wrap the
work in `() => json::loads(text)` to run it inside the boundary.

## Rules

- Resolve the associated operation through the ordinary imported
  `python::PyObject` type or its alias. Require exactly one positional
  Goo function of type `() => T`. Named functions, stored closures,
  bound methods and lambdas use the usual function value rules. Use a
  known success type to check a context-dependent lambda. Reject
  explicit type arguments, named arguments and nonzero arity.
- Evaluate the function expression once, before installing the handler.
  Invoke that value once, synchronously. Put default expressions or
  a fallible receiver lookup inside the lambda to protect them. A
  missing imported module still fails during program loading.
- Return `Result<T, PyObject>`. There is no conversion to a Python
  callback, no conversion of `T` to a Python object and no implicit
  flattening. `()`, closures, structures, lists and inner `Result`
  values all follow the same rule. Even an inner `Err` is a successful
  invocation. Operators such as `!` keep their usual meaning.
- Catch Python `Exception` instances from the invocation, including
  nested calls, dynamic access, return checks and manager cleanup.
  Keep the actual exception and its traceback. `KeyboardInterrupt`,
  `SystemExit` and other exceptions outside that class propagate. This
  operation does not provide recovery from Goo traps.
- Managers inside the function get their normal chance to handle an
  exception before the boundary. An enclosing manager sees an ordinary
  return after recovery. Ordinary Goo garbage collection applies.
  This operation makes no promise to release temporary handles at the
  end of each call. Keep an explicit Python callback where a loader
  depends on a separate callback heap for bounded tensor lifetimes.
- Use the existing checked Python region on CPython bytecode and on
  native Python hosts, including importable modules. Reject the
  Python type on Wasm. No new keyword, implicit import or runtime
  dependency is needed.

## Alternatives and costs

A new `try` expression would require specifying control flow across
arbitrary blocks. A zero-input function already has a defined return
boundary and capture rules. It can add a closure and a call. Keep the
shorter binding form for a single static call and use a real Python
callback for libraries that retain one.

## Compatibility

Existing bindings, checked conversions and Python callbacks keep
their behavior. Users opt in by importing the type and calling the
new member. The operation introduces no new representation for
functions or results.

## Verification

Run the guide and exercise inferred and explicit function types,
nested results, short circuiting, evaluation order, errors before
entry, cleanup, exception identity, traceback, interrupts and invalid
calls. Check CPython 3.12 through 3.14, native and bytecode, rejection
on Wasm and real file readers including their failure paths.

## Open questions

A separate design could cover raising a stored exception from Goo.
No new exception syntax is needed for this operation.

## Decision and evidence

Implemented in the [call checker](../src/check/calls/prelude.rs)
and the [shared Python handler](../src/check/python.rs). Reusing a
Goo function keeps captures and control flow ordinary. It also
lets the compiler pack the actual return type directly into `Ok`.
[File loading](../workloads/rotary_train/src/base.goo) and
[parallel state handling](../workloads/byte_lm/src/parallel_state.goo)
use the new operation. The shard loops retain their explicit Python
callbacks to release temporary tensors at predictable points.

The [CLI suite](../tests/cli/python_attempt.rs) and its
[Goo](../tests/fixtures/python_attempt.goo) and
[Python](../tests/fixtures/python_attempt.py) fixtures exercised
both hosts on CPython 3.12 through 3.14. These covered the guide,
diagnostics, nested results, computed callees, cleanup, interrupts,
traceback identity and 3,000 mixed successes and failures. Full
debug and release checks, native conformance, artifact reproduction,
local two-worker Gloo, and CPU and CUDA loader checks passed.
