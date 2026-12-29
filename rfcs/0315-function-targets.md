# RFC 0315 · Function targets in a Python module

**Status** Implemented
**Opened** 2026-12-29
**Related work** [Targets](0003-targets.md), [native bindings](0310-native-bindings.md), [TileLang](0313-tilelang-kernels.md)

## Problem

A Python application can use a TileLang kernel, a CPU loop and a portable
Wasm routine in one operation. A package-wide switch cannot say which
function should run where. Moving each function into a different project
also splits type checking and makes the caller manage three interfaces.

## Guide

On Linux with Clang and matching CPython headers, run this
file with `goo run pipeline.goo`. It prints `42`.

```goo
fn main() {
  println(classify(score("goo")));
}

#[target(native)]
fn score(text: str) -> i32 {
  len(text) * 14
}

#[target(wasm)]
fn classify(score: i32) -> i32 {
  if score > 0 { score } else { 0 }
}
```

Keep Python orchestration in ordinary functions. Put `#[kernel(tile)]` on
the device calculation. Use `goo tile` to inspect its schedule separately.

## Rules

* `#[target(native)]` and `#[target(wasm)]` apply to concrete package
  functions with Goo bodies. A function has at most one target. Tests,
  methods, multi declarations, bindings and kernels cannot carry it.
* Check the package once, including private declarations. Keep ordinary
  name resolution, argument evaluation, defaults and return inference.
  A target selects an implementation, with no change to overload lookup.
  Reject a default that reuses fields consumed by destructuring a Python
  input. Destructure it in the host and pass the fields explicitly.
* A Python build links one native extension and one Wasm module when
  needed. An ordinary call or a call through a stored function uses the
  selected backend. A backend takes along each unmarked helper it calls.
  Shared helpers can have more than one compiled copy. Within a backend
  calls stay local. A helper cannot cross into another explicit target.
  For example `#[target(wasm)] fn f(x: i32) -> i32 { native_step(x) }`
  fails if `native_step` selects native. Move the two calls to a host
  function, or share an unmarked portable helper.
* Boundaries accept `i32`, `bool`, `int`, `float`, `complex`, `str`, `bytes`,
  `NoneType`, lists and tuples of supported values. Pass them by value.
  Native code can also take and return Python
  references, preserving the original object. Wasm receives independent
  data in linear memory. Keep Python references, imports, files, process
  arguments, stdout, native libraries and exception handlers outside a
  Wasm function. A trap raises a Python `RuntimeError`. The next call
  runs in a fresh instance.
* A standalone Wasm or native build can use its own explicit target.
  Reject a reachable incompatible target with a diagnostic that points
  to the Python host. Python stubs report the source API.
* Check each reachable backend independently. Only a reachable native
  function requires the Goo native toolchain. The Wasm binary lives in
  the bytecode. Wasm linear memory uses little-endian numbers. Convert
  explicitly when reading or writing memory, regardless of host byte order.
* For local builds append `.native.so` for the native extension and
  `.wasm.so` (`.wasm.pyd` on Windows) for the bundled Wasmi host. Load
  these relative to the module. A compiler without an embedded Wasm
  host uses the installed `_goo_wasm` extension.
* A Python wheel with Wasm and no native code carries the guest, uses
  `cp3XY-none-any` and requires the exact `goo-wasm-host` version that
  defines its signatures. Install that extension for the destination.
  Merge this pin with the ordinary Python requirements. Reject a
  conflict or a dependency on the package itself. A wheel with native
  code carries local libraries, a platform tag and a `1mixed` build tag.
  When the Rust target cannot build a shared Wasm host, both local runs
  and mixed wheels with Wasm use the installed host.

## Alternatives and costs

Selecting TileLang as the package target duplicated Python code generation
and could not express this example. Requiring a handwritten Python binding
would expose ABI details at every call. The compiler can build the adapters
once and validate them together with the package. Calls still pay for
conversion, so place a loop or a batch operation behind the boundary.

## Compatibility

The default Python target hosts the module. Remove `-t tilelang` and keep
`#[kernel(tile)]` and `goo tile`. Ordinary Python modules retain their
single-file output. A mixed Python build must travel with its private
libraries and uses a local platform wheel.

## Verification

Exercise direct calls, callbacks, private helpers, mixed module imports,
test discovery, wheels, rejected signatures, real device execution and
traps followed by successful calls. Verify that an unavailable backend
cannot silently fall back to Python. Compare the portable wheel across
build hosts and execute it on both little-endian and big-endian machines.

## Open questions

Additional data types, direct calls between two different backends and
other host platforms can follow independently.

## Decision and evidence

The original TileLang switch only required a kernel to exist before
running the Python emitter. The local design discussion favored one
host with an explicit backend for each critical function. The
[mixed example](../examples/mixed_pipeline) exercises all four paths
in one module. The [compiler and CLI tests](../tests/cli/function_targets.rs)
check placement, diagnostics, inspection and missing libraries. The
[Python client](../tests/fixtures/function_targets.py) observes actual
calls through the native extension and Wasmi. [Wheel tests](../tests/cli/wheels.rs)
cover a native dependency used alongside Wasm, and [TileLang tests](../tests/cli/tilelang.rs)
run the classifier against PyTorch on CPU and CUDA.
The [distribution tests](../tests/cli/wasm_distribution.rs) cover a
portable wheel, host requirements, and dead native code. The same
[client](../tests/fixtures/wasm_distribution.py) can run on either byte order.

For CPython 3.13 the fixture produced byte-for-byte identical application
wheels on Linux x86-64 (glibc and static musl), Linux s390x under QEMU
and Windows x64 under Wine. The client exercised numeric values, UTF-8,
byte strings, nested containers and recovery after a trap. The s390x
mixed wheel ran with both private libraries. The static musl compiler
used the installed Wasmi host for local runs and mixed wheels.
