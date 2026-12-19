# RFC 0167 · Goo callbacks for Python

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Python imports](0141-python-imports.md), [extensions](0144-python-extensions.md), [typed bindings](0165-typed-python-bindings.md), [recoverable calls](0166-python-results.md)

## Problem

Moving one function from Python to Goo should still leave it usable as
a key for `sorted`, a transform in an iterator or a gradient hook on a
PyTorch tensor. Those APIs can keep the callable after the Goo function
returning it finishes. Both targets need to preserve captures, report
argument errors and release retained state when Python drops the callback.

## Guide

Import the object type explicitly and convert a typed Goo function with
`PyObject::callback`. Here `nearest` returns before the first comparison.

```rust
use python::PyObject;
use python::builtins as py;

fn nearest(goal: i32) -> PyObject {
  PyObject::callback((n: i32) => abs(n - goal))
}

fn main() {
  let key = nearest(4);
  let order = py::sorted([5, 3, 9, 2], key: key);
  println(str(order));
  println(int(key(11)));
}
```

```text
[5, 3, 2, 9]
7
```

Run with `goo run file.goo -t python` or `goo run file.goo -t native` on
Linux with matching CPython development files. The same factory can be
a `pub fn` in a bytecode library or native extension.

Passing a Goo closure directly as `key: (n: i32) => n` is an error.
Wrap the closure with `PyObject::callback`. To select one of several
overloads, first give the function a concrete type, as in
`let f: (i32) => i32 = score;`.

## Rules

- Provide `callback` on the lexically resolved `PyObject` type,
  including aliases. The name introduces no implicit import. A local
  Goo type with the same spelling keeps its own associated functions.
  The adapter takes one positional expression with a known Goo
  function type. Evaluate it once. Existing contextual typing for
  references to built-in members still applies.
- Return a Python callable as `PyObject`. It takes exactly the
  function's declared positional inputs. A discarded position still
  occupies one slot. As with other stored functions, supply all
  arguments, even those with defaults. Reject Python keyword arguments
  and incorrect arity with `TypeError`.
- Each input must be `PyObject`, `None`, `i32`, `int`, `bool`, `float`,
  `complex`, `str`, `bytes` or `bytearray`. Use the exact type, range,
  snapshot and UTF-8 checks of [typed Python results](0165-typed-python-bindings.md).
  Report a failing argument's one-based position on type mismatch.
  A `PyObject` accepts any Python object and preserves identity.
- Accept the same set of result types and also `()`. Return the
  corresponding Python scalar, the original Python object or `None`
  for unit. Return a fresh `bytearray` for that result type. A Python
  exception escaping the Goo function reaches the caller. The existing
  target rules for errors in Goo code still apply.
- A callback can escape, call back into its module, run recursively
  or be called on another Python thread in the same interpreter.
  Retain the original closure's captures. Rebinding a local never
  changes the captured value. Python objects held in captures remain
  live references, including tensors with gradient history. Keep
  the module's imports available for each invocation.
- Goo manages captures automatically. Make Python references reachable
  from the callback visible to Python's cyclic collector. Discard
  temporary roots on errors as well as on success. A callback can be
  retained indefinitely and reused after an invalid call.
- Implicit conversion remains invalid. The adapter requires a Python
  host. The package, function typing and declaration order rules
  continue to apply. No new public C calling convention is introduced.

## Alternatives and costs

An adapter limited to the current stack frame would fail when a Python
iterator, event loop or autograd engine keeps it. Requiring a globally
exported function excludes captured values. Automatic conversion also
makes it easy to retain more state than intended. An explicit operation
marks the point where Python may keep a reference.

On bytecode a bound Python function can keep the existing Goo closure.
A native callback needs stable storage independent of the creating
activation and its thread. Saving the reachable Goo blocks and restoring
them for each call costs time proportional to the captured data. Keep
large tensors as `PyObject` references and use kernels for operations
that run once per element.

## Compatibility

Existing calls and import resolution are unchanged. An adapter is an
ordinary Python object. Its concrete Python class, introspection data
and support for pickling are unspecified. Sharing between independent
interpreters and passing Goo records as callback parameters are outside
this design. Rust users matching the compiler IR must handle the new
`PythonOp::Callback { adapter, closure }` variant.

## Verification

Run the guide, a lazy iterator and an actual PyTorch hook. Exercise
aliases, imports, reordered files, named functions, bound receivers,
nested closures, snapshots, identity, error propagation, parameter
limits and rejected signatures. Check repeated invocation after the
originating scope exits, reference cycles, GC pressure, reentry and
Python threads. Compare CPython 3.12 through 3.14 bytecode, native
executables and extensions. Verify target diagnostics, earlier portable
programs and deterministic builds.

## Open questions

Collection conversion, keyword-aware adapters and serialization for
multiprocessing are potential extensions.

## Decision and evidence

Adopted the explicit adapter so that Python APIs can retain a closure
without changing the types of existing arguments. The
[checker](../src/check/python.rs) produces a checked entry point once
per signature. Bytecode binds it with `functools.partial`. A
[native callback](../src/native/callbacks.c) keeps the captured Python
objects visible to the collector. The [runtime](../runtime/src/heap/native/callbacks.rs)
checks the snapshot size before copying, preserves sharing and cycles
and skips the contents of atomic blocks.

The [guide and rejection tests](../tests/cli/python_bindings.rs) and
[extension fixture](../tests/fixtures/python_callbacks.py) passed
on CPython 3.12 through 3.14. They exercise captured methods, a lazy
iterator, recursive entry, 500 calls on worker threads, 250 collected
cycles, finalizers and calls after exceptions. Native extension and
executable runs passed address and undefined behavior sanitizers.
The [PyTorch test](../tests/byte_lm.py) checked a retained gradient
hook after collection, its effect on one parameter and its removal
on CPU in FP32 and BF16.

Debug and release builds each passed 4,507 checks. The 436 earlier
Wasm and Python example artifacts retained identical bytes. Relinking
the runtime changed native files. All 101 application outputs, eight
library export lists and 200 tests in 103 native suites matched.
