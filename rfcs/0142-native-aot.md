# RFC 0142 · Native ahead-of-time compilation

**Status** Implemented
**Opened** 2026-12-19
**Related work** [Target semantics](0003-targets.md), [Managed values](0008-managed-values.md), [Standard library](0140-standard-library.md), [Python imports](0141-python-imports.md)

## Problem

After migrating a project, users want to compile CPU-intensive Goo code to machine instructions and distribute an executable that runs without a language runtime installation. Code that prepares training data should still use the same modules, GC and checked arithmetic.

## Guide

```rust
pub fn transitions(data: [i32]) -> i32 {
  let mut count = 0;
  for i in range(1, data.len()) {
    if data[i] != data[i - 1] { count += 1; }
  }
  count
}

fn main() {
  println(transitions([3, 3, 4, 4, 3]));
}
```

```text
2
```

Save as `runs.goo`. Use `goo run runs.goo -t native` or
`goo build runs.goo -t native -o runs` and execute `./runs`. Use
`goo test -t native` to run Goo tests. A call such as
`transitions([true])` fails the same type check as on the portable targets.

## Rules

- Expose `native` as a single target for check, run, build and test.
  The default target is Python. `both` means Wasm and Python.
  Native compilation selects the host architecture. The first implementation
  targets Linux with Clang and the system linker.
- Use the shared linked Goo IR. Lower to C11 for the LLVM toolchain, including
  structured control flow, explicit evaluation order, closure environments,
  checked indexing and defined integer behavior. Use a compiler-selected
  internal symbol for every function. Never paste source strings into C
  expressions or invoke a shell to assemble the command line.
- Emit an executable at `build/<name>` for an application, or a shared
  library at `build/lib<name>.so` for a package without a main function.
  Explicit `-o` overrides the location. Stage results and install them only
  after successful compilation and linking. Reject source and manifest
  destinations. Temporary builds for run and test leave user artifacts intact.
- Keep the managed runtime with the compiler and statically link the
  necessary code into native artifacts. Reuse the existing Rust primitive
  evaluator and GC. Native pointers can exceed the size of Goo words.
  Use 32-bit logical addresses in managed values and keep machine pointers
  private to the host boundary. Retain the existing sharing rules.
- Store words and binary64 components in host byte order. Keep the byte
  payloads of blobs unchanged, including the signed little-endian integer
  encoding. Use the same representation for literals and computed values.
  Wasm data segments and linear memory retain their own little-endian layout.
- A native library exports public functions with a `goo_fn_` prefix and
  public constants through `goo_const_` accessors. `i32`, `bool` and
  `float` have direct C representations. Other values use the documented
  managed layouts. Host references to managed results remain live until
  released. Keep a module's handles on the creating thread.
- `GOO_CLANG` names the compiler executable, defaulting to `clang`.
  Failure to find the toolchain is an actionable build error. Checking Goo
  code needs no host linker. A portable executable requires neither a Wasm
  engine nor CPython. A separate decision defines how native programs
  can opt in to hosting Python.

## Alternatives and costs

A direct LLVM emitter could control vectorization and debugging metadata
more precisely. C11 provides a small intermediate interface to Clang and
makes the generated control flow easy to inspect. This choice requires an
external native toolchain at build time. Keeping the existing Rust runtime
in an additional native archive increases the compiler's size. Shared
semantics and cross-target tests make that cost worthwhile.

## Compatibility

The existing Wasm and CPython emitters remain usable without Clang.
An unsupported host gets an explicit diagnostic for the native target.
Native artifacts depend on the selected host ABI. The layout of managed
values is experimental, as it is on Wasm.

## Verification

Compare standard library programs and package tests with both existing
targets. Check overflow, signed division and remainder traps, negative
indexes, nested loops, closures, Unicode, container operations and GC under
pressure. Compile and call a shared library from a separate process.
Verify the executable format, dependencies, permissions and failure atomicity.
Measure a numerical workload against host implementations and record the
environment and limits of any timing claims.

## Open questions

Additional targets and cross-compilation need toolchain and runtime
selection rules. Native Python hosting and device kernels are separate
extensions.

## Decision and evidence

The design discussion called for AOT compilation for performance while
keeping portable programs independent of Python. LLVM is an implementation
choice behind the native target.

[Native compilation](../src/native/mod.rs) uses the shared linked IR,
Clang and a [native address space](../runtime/src/heap/native.rs).
[CLI and C tests](../tests/native.rs) check the example, host roots,
traps and failed builds. The [target guide](../docs/native.md) records
the scalar [benchmark](../scripts/benchmark_native.ts) and ABI limits.
Enable native comparison in the [conformance suite](../tests/conformance.rs)
with `GOO_TEST_NATIVE=1`. Use `bun run scripts/reproduce.ts --native`
to include machine code, example output and package tests in verification.
