# RFC 0310 · Calling native libraries from Goo

**Status** Implemented
**Opened** 2026-12-28
**Related work** [Native code](0142-native-aot.md), [Python bindings](0165-typed-python-bindings.md), [NumPy and Polars](0309-numpy-polars-bindings.md)

## Problem

A package author wants to call a Rust Polars kernel on a Goo list
without starting Python. Another package needs NumPy's array C API on
an existing Python object. Both need to link compiled code and call
a symbol with a known signature.

## Guide

Declare the archive relative to the package's `Goo.toml`.

```toml
[package]
name = "measure"

[native]
stats = "libstats.a"
```

Bind an exported C symbol in a Goo source file.

```rust
fn total(values: [i32]) -> float = native::stats::total_i32;

fn main() {
  println(total([3, 4, 5]));
}
```

The C++ implementation in `stats.cpp` exports a C symbol.

```cpp
#include <cstddef>
#include <cstdint>
#include <numeric>

extern "C" double total_i32(const int32_t *values, size_t count) noexcept {
  return std::accumulate(values, values + count, 0.0);
}
```

Save the Goo code in `src/main.goo`. From the directory containing
`Goo.toml`, build the archive and run the program.

```sh
clang++ -std=c++17 -O2 -fPIC -c stats.cpp
ar rcs libstats.a stats.o
goo run -t native
```

```text
12.0
```

The native implementation takes a pointer to signed 32-bit values
and a length and returns a double. An unbounded Goo `int` has no
matching machine integer here. Use `i32` for the fixed-width contract.

## Rules

### Declaring and checking a call

- Each entry in `[native]` maps a Goo identifier to a relative `.a`
  path in the declaring package. Two dependencies can use the same
  local name and even export the same C symbol from separate archives.
  A consumer imports Goo functions through ordinary package paths.
- A plain function can use `= native::library::symbol;` as its body.
  The external symbol must be an ASCII identifier. Use `extern "C"`
  in C++ or Rust. A Rust implementation must also publish the symbol
  under that exact name. Parameter types are required. An omitted
  return type means `()`. Put defaults, generics, overloads and methods
  on Goo wrappers.
- Goo checks all declarations, including private functions. Named
  arguments follow the usual evaluation order. The external call
  receives each input once in declaration order. The signature
  appears in HIR and the native call appears in MIR and linked IR.
  The IR omits absolute archive paths.
- Only reachable calls need an archive. Reachable declarations for
  one symbol in the same archive must agree on its C ABI. Type checking
  never opens an archive or runs its build system. Linking verifies a
  function definition exists. The author must ensure its actual machine
  signature agrees with the declaration. A mismatch can corrupt memory.

### Calling convention

| Goo | C ABI | Direction |
| --- | --- | --- |
| `i32` | `int32_t` | Both |
| `float` | `double` | Both |
| `bool` | `bool` | Both |
| `()` | `void` | Result |
| `bytes` | `const uint8_t *` followed by `size_t` | Input |
| `[i32]` | `const int32_t *` followed by `size_t` | Input |
| `PyObject`, a Python class or a named view | `PyObject *` | Both, hosted by CPython |

The two buffer forms each occupy two consecutive C parameters.
The count is in elements. Read at most that many items, including
zero for empty input. Goo keeps the original storage alive throughout
the call. A callee must leave it unchanged and retain no pointer to
it after return. Goo's `[float]` stores handles to boxed numbers, so
it cannot supply a contiguous `double *`. This ABI exposes no Goo
handles and introduces no pointer types into source programs.

For `Result<T, i32>` the C function returns an `int32_t` status. For
`i32`, `bool` or `float` success, it receives one final pointer to an
initialized output slot. It must set that slot before returning zero.
`Result<(), i32>` needs no output slot. A nonzero status becomes
`Err(status)` and Goo ignores the output. The native adapter must
contain Rust panics and C++ exceptions before crossing the ABI.

Python arguments are borrowed references for the duration of the
call. Object results transfer one new reference to Goo. The host
keeps the GIL, propagates a pending Python exception, reports a null
object without an exception as `SystemError` and checks the declared
result class. The original Python object and exception identities
survive the call. A native call can bypass Python method dispatch.
A package must describe the behavior of its chosen entry point.

### Linking

The native backend uses GNU `ld` to extract reachable functions and
their dependencies into one relocatable object per archive. It
renames each requested entry, localizes other definitions and checks
the remaining function symbols. Clang links those objects with the
generated module and Goo's runtime. This isolates the Rust standard
library inside a Rust `staticlib` from the copy inside Goo. Each
archive must supply its own private dependencies. System libraries
and the CPython host remain available at the final link.

Use trusted archives compiled for the same host. Build position
independent code for extensions and shared libraries. The compiler
supplies no general linker flags or build hooks through `Goo.toml`.

## Alternatives and costs

An [ordinary Python binding](0309-numpy-polars-bindings.md) works
with bytecode and keeps Python dispatch. A standalone native program
can avoid the interpreter entirely. Static archives add build time
and can increase artifact size. The linker isolates archives so that
a Rust library and the compiler can use different runtime settings.
A single process-wide table of external names would require unrelated
packages to coordinate symbol names.

## Compatibility

Existing two-part Python bindings keep their meaning, including
`native::sqrt` when a Python module is named `native`. Programs with
reachable native imports require `-t native` or `-t extension`.
WebAssembly and CPython bytecode reject those calls. Python stub
generation can still describe a native extension. Kernel bodies keep
their restricted operation set.

## Verification

Run `GOO_TEST_NATIVE=1 cargo test --locked --test cli native_bindings::`.
The [CLI tests](../tests/cli/native_bindings.rs) compile the C++ guide,
exercise signed status results, empty buffers and named arguments,
test Python references and failures, and check symbol visibility and
target diagnostics.

## Open questions

Shared libraries remain a separate design question. [RFC 0311](0311-native-objects.md)
adds managed objects, status handling, text and temporary arrays of
unboxed floats, text and native pointers. Its extended ABI supersedes
the corresponding representation limits above.

## Decision and evidence

The C++ guide ran without CPython. The initial Rust experiment found
duplicate runtime symbols when combining static libraries. Isolating
each archive allowed the Rust adapters to coexist and kept private
symbols out of Goo's public C interface. The same-name test binds
two functions with different machine signatures in separate packages.

The [scientific packages](../packages/native/README.md) exercise both
paths. Polars ran on Goo lists with the Python interpreter and
configuration paths set to missing files. The NumPy adapter computed
products on strided, read-only arrays even when Python overrides
rejected dispatch. The [comparison tests](../tests/fixtures/native_statistics.py)
passed on CPython 3.12, 3.13 and 3.14.
