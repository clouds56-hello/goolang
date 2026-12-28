# RFC 0311 · Managed native objects

**Status** Implemented
**Opened** 2026-12-29
**Related work** [Native calls](0310-native-bindings.md), [garbage collection](0008-managed-values.md), [operator protocols](0154-operator-protocols.md)

## Problem

An array can outlive the native call that creates it. Its transpose
can share storage. A table can hold an entire query plan. A scalar
result and a read-only list input cannot express these relationships.

## Guide

A native type names its release function. Assigning a value to another
name keeps the same object. Goo collects it once every reference is gone.

```toml
[package]
name = "sample"

[native]
math = "libstats.a"
```

In `src/main.goo` declare the type and three operations.

```rust
type Num = native::math::release;
fn make(x: float) -> Num = native::math::make;
fn read(x: Num) -> float = native::math::read_number;
fn write(x: Num, value: float) = native::math::write_number;

fn main() {
  let x = make(3.0);
  let y = x;
  write(y, 4.0);
  assert(x is y);
  println(read(x));
}
```

Save the following as `stats.cpp`.

```cpp
#include <new>

extern "C" {
  void *make(double n) { return new (std::nothrow) double(n); }
  double read_number(void *p) { return *static_cast<double *>(p); }
  void write_number(void *p, double n) { *static_cast<double *>(p) = n; }
  void release(void *p) { delete static_cast<double *>(p); }
}
```

```sh
clang++ -std=c++17 -O2 -fPIC -c stats.cpp
ar rcs libstats.a stats.o
goo run -t native
```

```text
4.0
```

`Num {}` is a type error. Use the package's constructor. There is no
pointer cast, manual release or lifetime annotation in Goo.

## Rules

- `type Name = native::library::release;` defines a distinct opaque type
  with no type parameters or fields. A public type can cross package
  boundaries. Aliases, methods, containers and closures keep its identity.
  The release function must be a C symbol of type `void (*)(void *)`.
  Calling that symbol by a second native binding in the same linked
  program is rejected.
- An input is a borrowed pointer, valid through return. A successful
  output transfers one non-null pointer to the runtime. Returning NULL
  for an object on success raises `RuntimeError`. Each successful return
  must supply its own release obligation, even if the underlying storage
  is shared. A native view must keep its backing allocation alive.
  The library must never store a Goo pointer.
- Aliases of one Goo handle compare identical with `is` and equal by
  default. Two calls that create distinct handles have distinct identity.
  A user-defined equality protocol can change `==`. Assignment through a
  receiver can modify the underlying native allocation without rebinding
  the Goo variable.
- The collector tracks each external allocation by handle and checks
  its nominal type before extracting the pointer. Release runs on the
  owning thread during collection or heap teardown. Its timing is
  unspecified. It cannot fail, panic, call back into Goo or use Python.
  Native references are opaque to the collector. Libraries must break
  any cycles entirely inside native storage.
- Adjacent packages can refer to the same archive with a leading
  `../`. Resolve those prefixes against the canonical package root,
  without opening the archive. Preserve parent traversals after other
  names because they can cross symbolic links.

### Additional C representations

| Goo type | C inputs | C result |
| --- | --- | --- |
| Native object | `void *` | `void *` |
| `str` | `const uint8_t *, size_t` | `NativeText` |
| `[str]` | `const NativeText *, size_t` | Unsupported |
| `[float]` | `const double *, size_t` | Unsupported |
| List of native objects | `void *const *, size_t` | Unsupported |

`NativeText` is a struct containing a pointer to constant UTF-8 bytes
followed by a `size_t` byte count. Embedded zero bytes are valid. Return
valid UTF-8 that remains readable until Goo copies it immediately on
return. Temporary input arrays exist only during the call. The
compiler unboxes a list of floats and builds temporary pointer or
text arrays for other list inputs. Existing `[i32]` and `bytes`
keep the original read-only layout.

### Failure

The existing `Result<T, i32>` convention also accepts native objects as
the success value. To expose a normal return with a catchable failure,
use `#[native(status)]` on a plain native declaration. This selects a C
ABI with an `int32_t` return code and a final pointer to the success
result, omitted for unit. It cannot be combined with a Goo `Result` or
Python references. A zero status transfers the initialized output.
On failure the library retains responsibility for cleanup.

| Status | Exception |
| --- | --- |
| 1 | `ValueError` |
| 2 | `IndexError` |
| 3 | `KeyError` |
| 4 | `TypeError` |
| 5 | `OverflowError` |
| 6 | `NotImplementedError` |
| Other nonzero | `RuntimeError` |

These failures participate in `#try` and context cleanup. No native
exception or panic may unwind across the call.

## Alternatives and costs

An integer table needs manual reclamation and lets callers fabricate
stale references. Making every object a Python class requires CPython
to run otherwise independent applications. Native objects need a
trusted implementation, a host build and a release entry point.

## Compatibility

The new forms use the [native backend](../docs/native.md). Wasm and
bytecode continue to reject reachable native calls. Native Python
extensions can use these objects internally. Export a supported value
to Python or provide a Python class in the adapter. A Python callback
cannot retain a captured native object across heap activations.

## Verification

Run `GOO_TEST_NATIVE=1 cargo test --test cli native_bindings::` and
`cargo test -p goo-runtime --features native`. Check the runnable
example, shared archives, collection under allocation pressure, invalid
pointers, aliases, release counts, typed status failures and rejected
signatures.

## Open questions

Sharing object graphs with a foreign garbage collector requires a
separate traversal and thread-safety contract.

## Decision and evidence

The [CLI tests](../tests/cli/native_bindings.rs) exercise the example
and a library that counts live values. The [runtime tests](../runtime/src/heap/native/resources.rs)
cover suspension, reset, roots and release. The design keeps all
machine pointers in the native implementation.
