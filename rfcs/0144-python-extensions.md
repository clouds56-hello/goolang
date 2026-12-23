# RFC 0144 · Importable native Python extensions

**Status** Implemented
**Opened** 2026-12-19
**Related work** [Python imports](0141-python-imports.md), [Native compilation](0142-native-aot.md), [Native Python hosting](0143-native-python.md)

## Problem

Python projects should be able to replace one module with compiled Goo
and continue running the rest of their application in Python. An ordinary
C shared library does not expose Python methods, exception handling or GC
integration. The numerical kernel interface also needs a way to pass live
tensors to machine code.

## Guide

Save this file as `model.goo`.

```rust
use python::PyObject;

pub const SCALE: float = 2.0;

pub fn adjust(value: float, bias: float) -> float {
  value * SCALE + bias
}

pub fn remember(model: PyObject, batch: PyObject) -> PyObject {
  model.append(batch);
  batch
}

pub fn positive(value: i32) -> i32 {
  assert(value > 0);
  value
}
```

Run `goo build model.goo -t extension -o model.so`. In Python, import
the result from its directory.

```python
import model

assert model.adjust(3.0, 1.0) == 7.0
items = []
batch = object()
assert model.remember(items, batch) is batch
assert items[0] is batch
try:
  model.positive(0)
except AssertionError:
  assert model.positive(2) == 2
else:
  raise AssertionError("missing Goo failure")
```

[RFC 0278](0278-python-callable-parameters.md) extends this interface
to direct function parameters. For example, Python can now pass
`abs` to `pub fn run(f: (i32) => i32) -> i32 { f(1) }`. Returning
a Goo closure from an extension still requires an explicit
[callback adapter](0167-python-callbacks.md).

## Rules

- `goo check -t extension` validates the export surface. `goo build -t
  extension` emits a CPython shared object for the host platform.
  The default path is `build/<package>.so` with hyphens mapped to
  underscores. With `-o`, use the file's initial name before a dot.
  Require an ASCII identifier for the module initialization symbol.
  Extensions load through Python. Keep run and test for programs and
  test suites. Keep existing defaults.
- Compile Goo with the native backend. Use headers selected by
  `GOO_PYTHON_CONFIG` or `python3-config`. The loading interpreter
  supplies the CPython symbols and must match the build ABI. No interpreter
  startup or shutdown in the extension. Use per-module Python bindings.
  Execute imports once when the module loads. Importing an application
  exposes its public declarations without invoking `main`.
- Use the existing host export names and constants. Accept all arguments
  positionally in declaration order. Convert Python objects to native
  Goo scalars, byte arrays, lists and tuples according to the public
  signature. Check scalar and container types recursively. Reject
  unsupported public signatures with a diagnostic before code generation.
  Return ordinary Python values, including dictionaries, sets, ranges
  and memory views. A unit result becomes `None`.
- Preserve `PyObject` identity in both directions. Copy native collections.
  Keep the calling thread's managed roots and temporary Python references
  live for the duration of a call. Clean them up before returning, including
  on an exception. Give each nested call its own heap and reference scope.
  Restore the outer scope on return. Respect Python's recursion limit.
- Forward Python exceptions, including the original instance. Map
  [recoverable Goo failures](0304-runtime-exceptions.md) to their
  matching Python classes. Other Goo traps raise `RuntimeError`.
  An invalid argument raises `TypeError`.
  A later call must still work. A native C library's process-level trap
  behavior remains unchanged.

## Alternatives and costs

Ordinary bytecode libraries remain useful for portable deployment.
Loading a compiled extension avoids the interpreter loop in Goo bodies.
This choice requires a separate artifact per Python ABI and platform.
Signatures containing records, unions or closures need their own stable
mapping before they can be exposed directly.

## Verification

Import compiled modules with CPython 3.12, 3.13 and 3.14. Check order,
constants, snapshots, object identity, repeated calls after exceptions,
argument errors, isolation of separate module instances and clean import
failure. Exercise the entire language model through an extension and
compare its output, gradients and weights against the PyTorch reference.

## Open questions

Numerical kernels need a separate contract for dtype, device, layout
and autograd.

## Decision and evidence

Support incremental migration in either direction. A Python extension
serves an existing Python host and keeps its error handling intact.

The initial prototype rejected nested entry. A callback between two
instances of the same module exposed the limitation. Suspending the
outer heap makes that use case and direct callbacks safe while leaving
the original GC handles intact.

The [extension emitter](../src/native/extension.rs) generates CPython
entry points with a [per-call exception boundary](../src/native/extension.c).
[Integration tests](../tests/extensions.rs) cover all three ABIs,
concurrent calls, nested GC, module isolation and recovery from exceptions.
The [training comparison](../tests/byte_lm.py) matched the independently
computed logits, gradients, loss and weights on both CPU and CUDA.
