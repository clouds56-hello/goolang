# RFC 0143 · Opting in to Python from a native application

**Status** Implemented
**Opened** 2026-12-19
**Related work** [Calling Python](0141-python-imports.md), [Native compilation](0142-native-aot.md)

## Problem

After replacing the application logic of a training project, a team still
needs PyTorch for tensors, automatic differentiation and device libraries.
They should be able to compile the Goo functions ahead of time and retain
those Python objects throughout training.

## Guide

```rust
use python::collections::Counter;
use python::json;
use python::PyObject;

fn score(counts: PyObject, x: float) -> float {
  let n = float(counts["green"]);
  n * x + 0.25
}

fn main() {
  let counts = Counter(["green", "red"]);
  counts.update(["green"]);
  println(score(counts, 1.5));
  println(json::dumps(counts, sort_keys: true));
}
```

```text
3.25
{"green": 2, "red": 1}
```

Save as `score.goo`. Run `goo run -t native score.goo` with CPython
development files and Clang installed. The same program works on
`-t python`. A direct assignment such as `let n: float = counts["green"];`
fails type checking because the lookup returns a Python object.

## Rules

- Keep import syntax, lexical resolution, eager import order and explicit
  conversions from RFC 0141. A native executable or test binary with any
  Python import opts into the CPython C API. Portable programs do not probe
  Python, link it or start an interpreter. Neither checking nor building
  executes an imported package.
- Compile Goo control flow, functions and numerical code to machine code.
  Use the embedded interpreter only for Python operations. Select headers
  and libraries with `python3-config` or `GOO_PYTHON_CONFIG` at build time.
  Support standard CPython 3.12 through 3.14. At runtime `GOO_PYTHON`
  can name a matching virtual environment's interpreter. Honor configured
  package paths and avoid prepending the temporary artifact directory.
  The bytecode format option has no effect on native linking.
- Keep a strong reference to every live `PyObject` in a managed value.
  Preserve Python identity when passing a value back, including inside
  a collection. Release unreachable references on the interpreter thread.
  Never call Python finalizers while the Rust heap is borrowed.
- Convert Goo primitives, ranges and collections to equivalent Python
  values using their checked types. Native Goo containers cross this
  boundary as snapshots. Keep state that a foreign library mutates as a
  `PyObject`. This also avoids copying tensors or large Python buffers.
  Goo functions and records still require an adapter.
- Evaluate the callable, arguments and keywords in Goo order. Preserve
  subscriptions and saved callables. Explicit scalar conversion follows
  the Python constructors, including wrapping to 32 bits for `i32`.
  Surface an unhandled exception with its Python diagnostic and a failed
  process status. Flush output produced before a failure.
- Native C libraries remain independent of CPython. Use `-t python`
  to expose such an import graph to a Python host until a separate
  extension-module interface is available. Wasm still rejects Python imports.

## Alternatives and costs

Embedding a complete bytecode program would leave the control loop in the
interpreter. A subprocess bridge would require serialization of model,
optimizer and tensor state. Sharing an interpreter has a startup cost
and binds the executable to a CPython ABI. Explicit imports keep this
cost out of the portable target. Copying native collections cannot reflect
a Python mutation back into Goo. Use Python-created containers when the
application depends on shared mutable state.

## Verification

Run the guide and training workload on both available host paths.
Exercise imports, shadowing, order, nested collections, Unicode, arbitrary
integers, identity, Python exceptions, finalization, compiler failures
and virtual environments. Check that portable artifacts have no CPython
dependency. Confirm the native workload matches bytecode on CPU and CUDA
where available.

## Open questions

A Python extension module needs exception translation and a callable
interface for native exports. Typed buffers for device kernels need
explicit shape, dtype, stream and lifetime rules.

## Decision and evidence

The design discussion identified migration and model training as the
first clients of native Python hosting. Keep a single shared typed IR.

The [native emitter](../src/native/python.rs) uses checked argument
types and [CPython calls](../src/native/python.c). The
[embedding tests](../tests/native_python.rs) cover the guide, object
identity, GC, snapshots, failures, Python-free programs and test binaries.
The [training comparison](../tests/byte_lm.py) verified all 18 checkpoint
tensors for native and bytecode runs on CPU and CUDA. See the
[native guide](../docs/native.md) for setup and deployment constraints.
