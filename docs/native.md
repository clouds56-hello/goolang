# Compile to native machine code

Use `-t native` on Linux with Clang and a system linker.
The native backend currently links ELF libraries with a linker version
script. This platform requirement also applies to reachable
`#[target(native)]` functions in a Python module. The
[Python and Wasm combination](targets.md#choose-a-backend-for-one-function)
can run independently of this toolchain.

The compiler ships the Goo runtime. A portable Goo executable can run on a
compatible host with its usual system libraries and no Goo installation,
Python interpreter or WebAssembly engine.

```sh
goo check examples/checkout -t native
goo run examples/checkout -t native
goo build examples/checkout -t native
./examples/checkout/build/checkout
goo test std -t native
```

With `-t native`, `goo run` and `goo test` use temporary executables. Each selected test
runs in its own process. `goo build` stores an application at
`build/<name>` with user execute permission. Use `-o path` for an exact
destination or `--out-dir dir` for a different build directory. A failed
compile or link leaves previous artifacts intact. Set `GOO_CLANG` to a
compiler executable path if Clang is outside the search path. Checking
a package does not invoke the linker.

Omitting `-t native` selects the default Python target. Use `-t both` with
`goo build` or `goo test` to include WebAssembly.

## Host Python in a native executable

An application or test suite with [Python imports](python.md) or
[unannotated function parameters](python.md#start-without-annotations)
uses CPython. Goo functions, loops and scalar kernels still compile to machine
code. The program uses the [CPython C API](https://docs.python.org/3/extending/embedding.html)
to call Python libraries. Python development files for CPython 3.12,
3.13 or 3.14 must match the runtime installation. Build the
[training workload](../workloads/byte_lm/README.md) on a host with
PyTorch installed.

```sh
goo check workloads/byte_lm -t native
goo build workloads/byte_lm -t native -o byte_lm
./byte_lm
GOO_DEVICE=cuda ./byte_lm
goo test workloads/byte_lm -t native
```

At build time `GOO_PYTHON_CONFIG` selects the configuration executable
that supplies `--includes --embed --ldflags`. Otherwise the compiler checks
for `<absolute GOO_PYTHON path>-config` before using `python3-config`.
Flags must be separable by whitespace. The linker uses
the reported absolute library directories as runtime search paths.
Use a trusted installation. At run time `GOO_PYTHON` selects the
interpreter path used for package discovery. It must match the linked
CPython version. The `--python-version` option only selects bytecode.

```sh
GOO_PYTHON_CONFIG=/usr/bin/python3.14-config goo build workloads/byte_lm -t native -o byte_lm
GOO_PYTHON="$PWD/.venv/bin/python" ./byte_lm
```

Checking does not load Python or require headers. A native application
loads imports at startup and keeps the generated artifact directory
off the default search path. Missing packages and uncaught exceptions
print Python diagnostics and fail the process. Libraries using the C
interface below cannot import Python. Use `-t extension` for a
[native Python module](python.md#compile-a-python-extension) or
`-t python` for a bytecode library.

Native Goo collections and buffers are copied into Python values.
Keep a Python list, NumPy array or PyTorch tensor as a `PyObject` to
preserve identity and mutations across calls. The collector keeps
those Python references alive and releases them on the interpreter
thread. Passing a `PyObject` inside a Goo list copies the list while
preserving the referenced object.

### Lifetime of Python temporaries

A small Goo handle may refer to a large tensor. Native code can
release a fresh handle after its final Python operation if there is
no other way to use the handle. Copies, stores in Goo collections,
calls into Goo and control flow can prevent that proof. The collector
also checks for Python allocation pressure at branches after Python
operations and in loops that can call Python. It traces live roots
before releasing anything from those checks. A finalizer can call
back into the same module.

Treat the exact time of finalization as an implementation detail.
Use `with` for resources that must close on a particular path.
See the [projection profile](../workloads/loss_profile/README.md#native-python-temporaries)
for a CUDA example.

To measure short calls without a tensor library, run this from the
repository root. The [test](../tests/fixtures/python_temporaries.py)
counts live inputs with weak references, then times seven calls
without the weak references and reports the median in milliseconds.

```sh
cargo build --locked --release
mkdir -p target/handles/bytecode target/handles/native
source_file=tests/fixtures/python_temporaries.goo
target/release/goo build "$source_file" -t python -o target/handles/bytecode/pressure.pyc
target/release/goo build "$source_file" -t extension -o target/handles/native/pressure.so
python3 -I tests/fixtures/python_temporaries.py target/handles/bytecode
python3 -I tests/fixtures/python_temporaries.py target/handles/native
```

The following run used CPython 3.14 on a Ryzen 9 5900X. Each call
processes 300 objects. Times include creating the retained objects
or tuples. The earlier native compiler is from commit `9d55f8b`.

| Loop | Earlier native peak | Current peak on either host | Earlier native ms | Native ms | Bytecode ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Read an attribute | 32 | 1 | 0.191 | 0.118 | 0.134 |
| Call methods | 10 | 1 | 0.579 | 0.340 | 0.226 |
| Keep 200 other Python objects | 31 | 1 | 0.859 | 0.672 | 0.393 |
| Keep 20,000 Goo tuples | 10 | 1 | 38.887 | 9.163 | 6.317 |

The peak counts only the transient inputs. The method returns its
receiver, so the test also exercises two handles for one Python object.
Bytecode was faster on three of these four cases. Measure your own
mix of calls and retained data.

## Call Rust or C++ from Goo

Use a native binding to call a C ABI function in a static archive.
For state that survives multiple calls, declare a [managed native
type](../rfcs/0311-native-objects.md) with its release symbol, such
as `type Array = native::math::release_array;`. The collector releases
the allocation when the final Goo reference disappears. The same guide
covers UTF-8 text, lists of floats and `#[native(status)]` failures.
The [complete C++ example](../rfcs/0310-native-bindings.md#guide)
computes the sum of a Goo list. In `Goo.toml`, name a library relative
to the package directory.

```toml
[native]
stats = "libstats.a"
```

Give the Goo function a typed signature and the external symbol name.

```rust
pub fn total(values: [i32]) -> float = native::stats::total_i32;
```

The matching function in C++ has this signature.

```cpp
extern "C" double total_i32(const int32_t *values, size_t count) noexcept;
```

Goo passes a read-only pointer and element count for `[i32]` or
`bytes`. Both refer to the original storage just for this call.
Scalars cross directly. A `Result<float, i32>` binding
expects the function to write a `double` through a final pointer
on success and return a signed status code. See the
[ABI table and lifetime rules](../rfcs/0310-native-bindings.md#calling-convention).

Use `goo check -t native` before building the archive. Build it with
the library's own tools, then use `goo run -t native` or
`goo build -t extension`. On Linux this needs Clang,
libstdc++ and GNU binutils with `ld --require-defined`, `objcopy`
and `nm`. Compile position independent code for shared libraries.
Only link trusted archives. Goo checks the declared types and symbol
names. The author must check that the external ABI matches.

### Run native Polars and NumPy

The [native statistics example](../examples/native_statistics/src/main.goo)
compares the median batch rate with a rate fitted to all observations.
It links two Rust libraries. The [Polars code](../packages/native/polars/src/lib.rs)
works on integer columns with no interpreter. The
[NumPy code](../packages/native/numpy/src/lib.rs) calls the array C API
with live CPython references.

From the repository root, select a [Python environment](python.md#use-numpy-and-polars)
with NumPy and matching development headers. Build both archives once.

```sh
PYO3_PYTHON="$GOO_PYTHON" cargo build --locked --release --manifest-path packages/native/Cargo.toml
goo run examples/native_statistics -t native
```

```text
median 240.0 tokens/s
fitted 224.0 tokens/s
```

See the [package guide](../packages/native/README.md) to run just
Polars without installing Python, check array requirements and
test both implementations against the Python libraries.

### Run array and data frame programs without Python

The [standalone packages](../packages/standalone/README.md) implement
array storage and arithmetic in Rust, solve linear systems with faer
and run queries through Rust Polars. Their default build has no
Python dependency.

```sh
cargo build --locked --release --manifest-path packages/standalone/Cargo.toml
goo run examples/model_neighbors -t native
```

```text
medium 0.50
small 1.00
```

The [search](../examples/model_neighbors/src/main.goo) scores the
available models by latency and memory. To run the existing batch fit
this way, [switch the dependency paths](../packages/standalone/README.md#switch-an-existing-application)
and keep the same Goo source. Use `allow_copy: false` to require a
shared read-only buffer when converting a numeric Series.

## Call a shared library

Build a package without `main` to produce `build/lib<name>.so`.
For example, compile [numbers](../examples/numbers/src/lib.goo) and a
C program in the same directory.

```sh
goo build examples/numbers -t native --out-dir .
clang host.c ./libnumbers.so -o host
./host
```

Save the following as `host.c` before compiling the host.

```c
#include <stdint.h>
#include <stdio.h>

extern int32_t goo_fn_gcd(int32_t, int32_t);

int main(void) {
  printf("%d\n", goo_fn_gcd(54, 24));
  return 0;
}
```

This prints `6`. A public function gets a `goo_fn_` prefix. A public
constant becomes a zero-argument getter with a `goo_const_` prefix.
Use the [host export name](targets.md#call-a-library). Names with a
module separator, a non-ASCII character or a leading `__goo_` are escaped
as `__goo_` followed by two lowercase hexadecimal digits per UTF-8 byte.
The ABI is experimental.

| Goo type | C parameter or result |
| --- | --- |
| `i32` | `int32_t` |
| `bool` | `bool` from `<stdbool.h>` |
| `float` | `double` |
| `Exception` and subclasses | `uint32_t` [class code](../runtime/src/exception.rs) |
| `None` | `uint32_t` with value zero |
| `()` | `void` result or a zero word in a parameter slot |
| Other managed values | `uint32_t` handle |

The managed [value layouts](targets.md#value-representation) use the
field order and widths in the Wasm column. In native memory, 32-bit
words, length prefixes and binary64 values use the host's byte order.
The bytes after a length prefix retain their own encoding, including
UTF-8 for `str` and signed little-endian bytes for `int`.
Inside a record, floats use handles to binary64 values.
References in fields and local variables are logical 32-bit addresses.
A host uses `goo_data` to access a live block. Casting a handle to a
machine pointer is invalid.

- `uint32_t goo_alloc(uint32_t bytes)` creates zeroed storage that
  stays live until `goo_reset`. Fill all required fields before calling Goo.
- `uint32_t *goo_data(uint32_t ref)` returns the block's base address and
  `uint32_t goo_size(uint32_t ref)` reports its size rounded up to a word.
  Unknown handles give a null pointer and zero size.
- Each managed return keeps a root alive. Call `void goo_release(uint32_t ref)`
  once per result when finished. The collector reclaims unreachable blocks
  automatically. `uint32_t goo_collect(void)` requests a collection and
  returns the number of blocks freed. `uint32_t goo_live(void)` counts blocks.
- `void goo_reset(void)` invalidates all existing handles. Use each handle
  on its original thread and in its defining library. A stale handle may
  be reassigned. Supply trusted, well-formed arguments. Handle
  [runtime exceptions](language.md#capturing-a-runtime-exception)
  inside Goo. An uncaught exception or a trap terminates the process,
  including a C host.

The [C fixture](../tests/fixtures/native_host.c) exercises the calling
convention, host input buffers and result lifetimes.

## Measure a corpus scan

The [corpus scanner](../examples/corpus_stats.goo) counts normalized
bytes, lines and training windows with a 64 KiB read buffer. Use the
[benchmark](../scripts/benchmark_corpus.ts) to time the compiled scanner
on a sparse file and on multilingual text with mixed line endings.

```sh
cargo build --locked --release
bun run scripts/benchmark_corpus.ts
GOO_COMPARE=/path/to/older/goo GOO_MIB=128 GOO_ROUNDS=5 bun run scripts/benchmark_corpus.ts
```

The default is three runs per input of about 64 MiB. `GOO_BIN` selects
the compiler. `GOO_COMPARE` adds a second compiler with support for
[file I/O](standard_library.md#files). The script alternates execution
order and verifies the expected counts on every run. Timings include
launch and output, with compilation and input preparation outside the
timed interval. Throughput uses raw input bytes. Peak RSS comes from
Bun's process resource usage and can include launcher overhead.

## Measure per-record processing

The [record benchmark](../scripts/benchmark_records.ts) times
[streaming lines](standard_library.md#streaming-lines) and the
[JSON Lines inspector](../examples/jsonl_stats.goo). It checks the
record and character counts for text and the decoded byte totals for
JSON. Short records emphasize per-item work. Long strings, Unicode and
escapes exercise different paths through the parser.

```sh
cargo build --locked --release
bun run scripts/benchmark_records.ts
GOO_HOSTS=native,python,bun,node GOO_SELECT=LF,CRLF,long,unicode GOO_MIB=8 bun run scripts/benchmark_records.ts
```

The defaults are `GOO_HOSTS=native,python`, `GOO_MIB=1` and
`GOO_ROUNDS=3`. `GOO_SELECT` accepts a comma-separated subset of `LF`,
`CRLF`, `short`, `long`, `unicode` and `escaped`. Each input rounds up
to a whole record. Choose the CPython interpreter with `GOO_PYTHON`.
Use `GOO_BIN` and `GOO_COMPARE` to compare two compilers supporting
both line readers. Results show artifact size and median elapsed time,
including process launch and excluding builds and input preparation.
On small inputs the cost of starting the host can dominate.

## Measure integer sorting

The [sorting benchmark](../scripts/benchmark_sort.ts) builds an
[integer workload](../workloads/integer_sort.goo) for native Linux and
Wasm on Bun. Each process performs six alternating ascending and
descending sorts. A stable JavaScript reference checks a checksum
that includes every position. Supply a corpus path to also fit a
[512-token vocabulary](../packages/bpe/README.md) on each host.
The script checks the complete vocabulary files for equality.

```sh
cargo build --locked --release
git show f97736c:docs/targets.md > target/train.md
bun run scripts/benchmark_sort.ts target/train.md
```

Use `GOO_COMPARE` for a previous Goo binary and `GOO_BIN` to override
`target/release/goo`. The script alternates the order for `GOO_ROUNDS`
rounds, five by default. It reports the median and individual elapsed
times including host startup, input creation and checksumming. Builds
and reference computation are outside the timer.

A Linux Ryzen 9 5900X run with Bun 1.4.4 compared the runtime from
`c2756aa` with the integer sorting change on the same workload.
Times are milliseconds across five runs on a shared machine.

| Work | Native before | Native after | Wasm before | Wasm after |
| --- | ---: | ---: | ---: | ---: |
| 65,536 integers | 72.3 | 16.0 | 114.0 | 123.0 |
| 65,536 with repeated keys | 105.7 | 32.8 | 153.7 | 148.0 |
| 262,144 integers | 308.0 | 66.3 | 212.9 | 200.9 |
| 262,144 with repeated keys | 456.6 | 144.5 | 299.6 | 302.6 |
| Fit on 28,713 bytes | 7,345.6 | 4,152.7 | 3,397.8 | 3,087.9 |

Direct `i32` and Boolean sorts order a copy of the values. Keyed
sorts still order indices so equal keys retain their input order.
The native runtime looks up each managed block once per phase.
Wasm already loads individual entries directly. Its timings varied
with input size and host startup. Rerun on the intended workload
before estimating a speedup.

## Measure a numerical workload

[Linear fitting](../workloads/linear_fit.goo) performs one million updates
to a single weight. The native compiler keeps binary64 temporaries in
registers in supported scalar functions. It preserves arithmetic order
and checks division by zero. More general code uses the shared managed
evaluator, including operations on arbitrary-precision integers.

```sh
cargo build --locked --release
bun run scripts/benchmark_native.ts
```

The script compiles once per target, warms up once, checks the final
weight on every invocation and reports the median of five runs. Times
include process startup and printing, and exclude building. Set
`GOO_BIN` or `GOO_PYTHON` to choose the compiler or interpreter.

A local run on an AMD Ryzen 9 5900X with Clang 23.1.5, CPython 3.14.10
and Bun 1.4.4 produced `1.4563697376527929` on all three targets.
The medians were 4.49 ms native, 487.87 ms on CPython and 3196.22 ms
on Wasm. This small loop highlights the cost of boxed arithmetic on the
other backends. It gives no estimate of speedups for PyTorch training,
which spends much of its time in external tensor operations.
