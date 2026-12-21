# RFC 0148 · Python context managers

**Status** Implemented
**Opened** 2026-12-19
**Related work** [Python imports](0141-python-imports.md), [Native Python](0143-native-python.md), [Extensions](0144-python-extensions.md)

See [RFC 0150](0150-core-context-managers.md) for Goo values and
[RFC 0224](0224-multiple-context-managers.md) for multiple managers.

## Problem

Training with PyTorch temporarily disables gradient recording for a
probe, switches CUDA streams during warmup and captures a graph for
replay. Each change has to be undone even if the model raises a Python
exception. A manual call to `__exit__` at the end of the block misses
early returns and exceptions. The same issue appears with files and
locks.

## Guide

Write `with name = manager { ... }` when you need the result of
`__enter__`. For a scope alone, write `with manager { ... }`.
Save this as `stream.goo` and run `goo run stream.goo -t python`.

```rust
use python::io::StringIO;

fn main() {
  with stream = StringIO() {
    stream.write("Goo");
    println(str(stream.getvalue()));
  }
}
```

```text
Goo
```

To inspect the manager after the block, keep it in a local variable.
Run the following `lines.goo` program with `goo run lines.goo -t python`
or `goo run lines.goo -t native`. The file-like object closes when
execution leaves the block. The inner manager suppresses the conversion
error so execution resumes after that block.

```rust
use python::io::StringIO;
use python::contextlib::suppress;
use python::builtins as py;

fn main() {
  let source = StringIO("first\nsecond\n");
  with reader = source {
    println(str(reader.readline().strip()));
    with suppress(py::ValueError) {
      py::int("invalid");
    }
    println(str(reader.readline().strip()));
  }
  assert(bool(source.closed));
}
```

```text
first
second
```

`with reader = source { println(reader); }` binds `reader` inside
the block. Using `reader` after the block is a scope error. Keep the
original `source` binding if you need to inspect it later. To use a
Python manager for a Goo string, wrap the string in `StringIO(text)`.

## Rules

- Apply the [context binding rules](0150-core-context-managers.md).
  A Python manager is evaluated once. Each block introduces a lexical
  scope and has the same unit-result rule as a loop body.
- Follow the synchronous [Python context manager protocol](https://docs.python.org/3/reference/compound_stmts.html#the-with-statement).
  Resolve the special methods on the type and retain the exit callable
  across the body. Bind the result of `__enter__` as an immutable
  `PyObject` if requested. An error during setup skips the body and
  does not call this manager's exit method.
- On normal completion, `return` or a loop transfer, call `__exit__`
  with three `None` values for each scope being left, innermost first.
  Evaluate the return or break value first. Transfers between points in
  the same scope keep the manager active.
- A Python exception escaping the body supplies its type, instance
  and traceback to `__exit__`. A truthy response suppresses it and
  execution resumes after the block. Otherwise the original exception
  continues. Failure in the exit method or in truth testing its response
  raises the new exception. Never repeat an exit. A body that always
  returns can still fall through via suppression.
- Apply the same rules to CPython bytecode, native applications, tests
  and compiled extensions. Preserve target-specific diagnostics for
  Goo traps. A trapped operation inside a native manager is reported
  to it as a `RuntimeError`. A Python import still precludes Wasm.
  Context operations cannot appear in numerical kernels.

## Alternatives and costs

Calling both methods directly keeps the grammar smaller but requires
users to reproduce exceptional control flow. A wrapper around a
callback would isolate control flow and prevent assignments to outer
bindings. Structured blocks require bytecode exception handlers and
native cleanup across calls. They allow unchanged Goo control flow and
use a Python library's own resource management.

## Compatibility

`with` is contextual at a statement boundary before an identifier.
Existing declarations, calls such as `with(source)` and qualified names
keep their meaning. No dependency or global binding is added to a file.
The rule introduces no ownership or lifetime restrictions.

## Verification

Run the guide across CPython 3.12 through 3.14 and the native hosts.
Check nested managers, lookup order, suppression, errors during setup
and exit, mutation of outer bindings, closures, early exits and
transfers across several loops. Verify ordinary programs still emit
unchanged artifacts. Exercise stream restoration and graph replay on
an actual CUDA workload.

## Open questions

Asynchronous managers, patterns in the binding and a general
exception-handling syntax would need separate designs.

## Decision and evidence

On 2026-12-22 the binding moved before the manager so the local name
appears in the same position as in a `let` initializer.

The byte transformer exposed a need to restore PyTorch's thread-local
state reliably. Reuse Python's established synchronous protocol and
Goo's lexical block rules.

The [bytecode emitter](../src/python/emit/contexts.rs) and
[native runtime](../src/native/contexts.c) implement the protocol.
The [CLI tests](../tests/cli/contexts.rs) run both examples, check lexical
diagnostics and exercise wide and deeply nested exception ranges.
The [shared host suite](../tests/contexts.py) passed on CPython 3.12,
3.13 and 3.14 for bytecode modules and native extensions, including
exception chaining, re-entry and reference release. The transformer
uses the same blocks for its loss probe and CUDA graph capture.
