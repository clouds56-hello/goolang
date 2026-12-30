# Running and embedding Goolang

`goo check`, `goo build`, `goo run`, `goo test` and `goo wheel` default to
`-t python`. A plain `goo build` produces CPython bytecode in `build/`.
For a portable package, `-t wasm` selects WebAssembly and `-t both`
builds both artifacts from one checked package. Both binary emitters
run inside the compiler without an interpreter or external linker.

```sh
goo build examples/checkout
goo build examples/checkout -t wasm -o receipt.wasm
goo build examples/checkout --python-version 3.13 -o receipt.pyc
goo build examples/numbers -t both --out-dir build/libs
```

Use [`goo build -t pyi`](python.md#generate-type-declarations-for-python-callers)
to write the package's Python type declarations separately. The
same stub can describe a bytecode module or native extension.

`goo check` checks compatibility with the selected target. Use `goo check -t both`
to verify portability. `goo run` and `goo test` use temporary files and leave
existing builds intact. Use `-t wasm` or `-t native` to run on another backend.
`goo test -t both` runs each test on CPython and Wasm and compares their output.

`#[kernel(tile)]` selects [TileLang](tilelang.md) for one function.
The default CPython module contains every implementation.
TileLang compiles the selected device code on first use. Preview one implementation without running the caller.

```sh
goo build examples/tile_ops
goo tile examples/tile_ops --kernel rms_norm --device b200
goo tile examples/tile_ops --kernel rms_norm --framework cann --emit source
goo tile examples/transformer_kernels --kernel flash_fwd --dim m=47 --dim n=97 --flag causal --emit tir
```

## Choose a backend for one function

In the default Python module, write ordinary Goo functions for
the Python host and select a backend on the functions that need one.
The [mixed classifier](../examples/mixed_pipeline/README.md) puts
all four backends in [one file](../examples/mixed_pipeline/src/main.goo).
Goo checks the whole package together.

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

Save this as `pipeline.goo`. On Linux with Clang and
[matching CPython headers](python.md#compile-a-python-extension),
`goo run pipeline.goo` prints `42`. `goo mir pipeline.goo`
shows the selected backend on each function.

| Declaration | Implementation in a Python build | Data at a call |
| --- | --- | --- |
| `fn` | CPython bytecode | Ordinary Goo and Python values |
| `#[target(native)]` | Private native extension built by Clang | Scalars, lists and tuples by value. Python references keep their identity |
| `#[target(wasm)]` | Wasm module executed by Wasmi | Scalars, lists and tuples by value |
| `#[kernel(tile)]` | [TileLang](tilelang.md) compiles for the selected device | Tensors and the kernel's scalar parameters |

The scalar types are `i32`, `bool`, `int`, `float`, `complex`, `str`,
`bytes` and `NoneType`. A function returning `()` returns `None` to
Python. Every list element and tuple field must also be supported.
Use `PyObject` or an imported Python class such as `Tensor` in a native
signature to share a live object. Wasm copies values to and from
[linear memory](#call-a-library). It never gets a Python pointer.
A tensor-to-list conversion can synchronize with a GPU. Keep the data
transferred per call small relative to the work inside the function.

Apply one target to an ordinary, non-generic package function with a
Goo body. The function can be private. Normal lookup, callbacks and
named arguments still work. If a default uses fields destructured
from a Python input, move that destructuring into a host wrapper.
A helper with no attribute is compiled
alongside each caller that needs it. Within a backend, functions call
each other directly. For a native step followed by a Wasm step, call
both from the host, as `main` does above. A Wasm helper chain cannot
use Python operations, native imports, host I/O or exception handlers.
A Wasm trap raises a Python `RuntimeError`. Use `#try(...)` in the host
to handle it. A native helper can call a [linked archive](native.md).

Only the native step in this example needs Goo's native backend. Remove
`#[target(native)]` from `score` to run it on CPython and keep `classify`
in Wasm. That version requires neither Clang nor Python development headers.

With a bundled Wasmi host, `goo build pipeline.goo -o model.pyc` writes
these files for the original example. Only reachable functions contribute
libraries.

| File | Contents |
| --- | --- |
| `model.pyc` | Python code, call adapters and the Wasm module |
| `model.pyc.native.so` | Compiled native functions |
| `model.pyc.wasm.so` | Wasmi and its PyO3 adapter for CPython 3.12 through 3.14 |

Keep these files together for local use. The loader looks beside the
bytecode, independently of the working directory. A missing library is
an import error. Local builds for Python and Wasm use `.wasm.pyd` on
Windows and `.wasm.so` on Linux and macOS. A compiler built without an
embedded host omits that file and uses the
[installed `goo-wasm-host` package](python.md#distribute-python-and-wasm).
Python and TileLang builds with no native or Wasm functions still
produce a single `.pyc`.

For distribution, [`goo wheel`](python.md#distribute-python-and-wasm)
can put the Python code and Wasm in one platform-independent wheel.
Wasm linear memory uses little-endian numbers, including length prefixes,
list entries and floating-point fields. The adapter explicitly encodes
and decodes these bytes. CPython values keep the host's representation,
so the same guest can run on a big-endian processor.

For example, the 32-bit length `3` is `03 00 00 00` in Wasm memory.
In a [native Goo buffer](native.md) on a big-endian host the length
is `00 00 00 03`. The three bytes of `b"abc"` that follow it have the
same order in both buffers.

`-t wasm` accepts `#[target(wasm)]` and `-t native` and `-t extension`
accept `#[target(native)]`. Each reports a reachable function selected
for the other backend. The default Python host can combine them.

## Process inputs

Use `goo run program.goo -t native -- --limit 12 "book one"` to pass
three values to [`std::env::args`](standard_library.md#arguments-and-settings).
Place all compiler options before `--`. Pass arguments directly to a
compiled executable or after the script name when launching CPython.
Test selectors are private. Imported Python modules, native libraries
and native extensions have no application arguments.

For CPython the compiler emits bytecode that reads `sys.argv` when
starting the program and `os.environ` on lookup. The isolated interpreter
works without site packages. Native executables use the arguments from
`main` and look up process settings without a Python dependency. The
Wasm CLI host supplies both inputs. Other embedders choose which keys
and arguments to provide.

The [standard module](../std/src/env.goo) uses a closed set of typed
function declarations for this boundary. The binding `host::argument`
accepts one `i32` and `host::environment` accepts one `str`. Both
return `Option<bytes>`. The compiler checks each declaration before
linking and drops unreachable bindings. See [RFC 0158](../rfcs/0158-process-inputs.md).

## File access

The [file library](standard_library.md#files) uses two further typed
bindings. `host::read_file` takes `(str, int, i32)` for the path, offset
and byte limit, returning `Result<bytes, i32>`. A limit of −1 reads the
remainder up to the 16 MiB scalar limit. `host::write_file` takes
`(str, bytes, bool)` for the path, data and append flag and returns zero
on success. Errors at this boundary use positive Linux errno numbers.
The public module maps these to `IoError`. CPython uses the standard
`os` and `stat` modules. Standalone native executables use Linux file
descriptors. The Wasm CLI host uses `node:fs` on Bun or Node.

These programs can read or write files with their launcher's permissions.
An embedding host can limit file access by deciding which operations to
provide and checking each request. See [RFC 0159](../rfcs/0159-file-io.md).

## Native code

Use `goo build -t native` on Linux with Clang. The [native guide](native.md) covers standalone executables, shared libraries, the C calling convention, GC handles and benchmarking. Choose `goo build -t extension` for an [importable native CPython module](python.md#compile-a-python-extension). Native compilation uses the same package rules and checked IR.

## NVIDIA PTX

Use `goo build -t ptx` for a device program containing the package's public [numerical kernels](kernels.md). To call the kernels on PyTorch tensors, build a CPU extension with `-t extension` or a CPU and CUDA extension with `-t extension --cuda`. A PTX file needs a device host. The scalar functions themselves run on Wasm, CPython and native.

## Call a library

WebAssembly and C supply every parameter in declaration order. Python callers can use [positional and keyword arguments](python.md#call-a-goo-function-by-name) for ordinary functions. Supply every argument unless the declaration uses [`#[python(defaults)]`](python.md#offer-defaults-to-python-callers). Direct Goo calls have their own [default argument rules](language.md#named-arguments).

A Python caller receives the [success value or an exception](python.md#return-a-checked-error-to-python)
for every outer `Result`. A string error raises `ValueError`.
An exception returned as `PyObject` propagates unchanged.
WebAssembly and C callers receive the complete `Result`.

A unique public name keeps its source spelling. If two [file modules](language.md#packages-and-names) both export `score`, use the qualified names. For example, access `east::score` as `exports["east::score"]` in a Wasm host or `getattr(module, "east::score")` in Python. The same rule applies to public constants.

A [`pub multi fn` group](language.md#public-overloads) belongs to the Goolang source interface. It creates no host symbol, even with one candidate. A separate module can expose an ordinary `pub fn` wrapper of the same name. Its host spelling stays short when it is the only export under that name.

A [`pub use` declaration](language.md#public-re-exports) adds a path for Goolang callers. The host still sees the original exports of the root package. To expose a dependency function or give a function an additional host name, declare a public wrapper in the root package.

Functions with [interface bounds](language.md#interface-bounds) or
[structural interfaces](language.md#structural-interfaces) in their
parameter or result types are Goo source APIs. The same applies to
generic functions with [collection key requirements](language.md#inferred-type-requirements).
Goo supplies their method tables and key kinds at each call. Expose a public wrapper
with a concrete signature or [accept a Python object](python.md#call-a-model-through-an-interface).

An import of [`std::collections::Sequence`](standard_library.md#reading-a-sequence)
works on its own on every target. Over a Goo value, the interface
uses the receiver's existing length and indexing operations.
[Reading a Python dataset](python.md#share-a-dataset-algorithm-with-goo)
requires CPython bytecode or a native Python extension.

The [numbers package](../examples/numbers/src/lib.goo) exports `gcd`, `is_prime`, `describe` and `SMALLEST_PRIME`. Its implementation can be shared by a JavaScript host and a CPython host. Run these commands from the repository root with CPython 3.14.

```sh
goo build examples/numbers -t both
bun examples/numbers/host.mjs
python3 examples/numbers/host.py
```

Both samples print the same values.

```text
gcd 6
2 is prime
97 is prime
```

The [JavaScript sample](../examples/numbers/host.mjs) also runs in Node.js. It reads the string returned by `describe` from WebAssembly memory. The [Python sample](../examples/numbers/host.py) imports a standalone bytecode module under an explicit name. Either sample accepts a path to the corresponding binary as its first argument. The [CLI tests](../tests/cli.rs) copy them into a temporary directory with only the compiled artifacts.

## CPython bytecode

Packages with [Python imports](python.md) or [unannotated function parameters](python.md#start-without-annotations) need a Python host. Use the default bytecode target or select [native Python hosting](native.md#host-python-in-a-native-executable) for applications and tests. Checking a package never loads imported modules. Use `goo check -t wasm` to check portability.

The bytecode format defaults to CPython 3.14. Set `--python-version` to match your interpreter. The same flag selects the default interpreter command for `run` and `test`. `GOO_PYTHON` overrides the executable path. It leaves the bytecode format unchanged.

| Flag | Default executable | Bytecode magic |
| --- | --- | --- |
| `--python-version 3.12` | `python3.12` | 3531 |
| `--python-version 3.13` | `python3.13` | 3571 |
| `--python-version 3.14` (default) | `python3` | 3627 |

For example, if `python3` is CPython 3.13, use the following commands.

```sh
GOO_PYTHON=python3 goo run examples/decimal --python-version 3.13
goo build examples/numbers --python-version 3.13
python3 examples/numbers/host.py
```

The `.pyc` file contains a [PEP 552](https://peps.python.org/pep-0552/) unchecked hash header with a deterministic content identifier, then a serialized module code object. The [Rust assembler](../src/python/assembler.rs) handles version-specific instructions, cache words and long jumps. The [serializer](../src/python/marshal.rs) writes the code objects without invoking CPython. The relevant upstream references are CPython's [bytecode documentation](https://docs.python.org/3.14/library/dis.html) and [marshal implementation](https://github.com/python/cpython/blob/3.14/Python/marshal.c).

Text casing follows [RFC 0032](../rfcs/0032-case-conversion.md). On CPython 3.12 and 3.13, lowercasing a string containing capital sigma (`Σ`) loads the standard library `re` module for the Unicode context rule. No third-party Python package is required.

Executing the file with a matching interpreter calls `main` once. Importing it only initializes the module. Call ordinary functions by position or by their declared parameter names. The generated wrappers check the exact Python types of scalar arguments, so a boolean supplied to an `i32` parameter fails. Only `i32` parameters wrap host integers to 32 bits. `int` preserves the complete value. `float` and `complex` parameters require the matching Python type. `None` parameters accept only the singleton. Both `None` and unit map to Python `None` at the boundary. The wrapper [checks lists and tuples recursively](python.md#check-list-and-tuple-inputs), including tuple length and nested `i32` conversion. For homogeneous lists it uses CPython's built-in `_operator` and `itertools` modules. Use well-formed Unicode strings and the declared layouts for other aggregate arguments. Calls may raise Python exceptions for failed assertions, bounds errors and arithmetic traps. Tracebacks currently identify the function in `<goolang>`. Use `goo check` for source-level compiler diagnostics.

A “bad magic number” error usually means the bytecode and interpreter versions differ. Rebuild with the matching `--python-version`. Changing a file's extension cannot change its format.

## WebAssembly

The `.wasm` artifact is a wasm32 module. `goo run -t wasm` uses Bun, falling back to Node.js when Bun is absent. Set `GOO_JS=node` to choose Node.js. A module containing reachable output imports `wasi_snapshot_preview1.fd_write`. Pure computation has no imports.

Modules with a reachable `#try` or cleanup use WebAssembly exception
handling (`try_table`). Goo uses a private tag while unwinding between
functions. An unhandled Goo exception becomes a trap at the export
boundary. [Inline capture](language.md#capturing-a-runtime-exception)
does not intercept arbitrary exceptions thrown by JavaScript imports.

Reachable argument and environment lookups independently import
`goo.argument` and `goo.environment`. The [CLI host](../src/wasm/run.js)
shows how to provide both. Each function takes three `i32` values and
returns an `i32`. The first input is an argument index or a pointer to
a length-prefixed key. The guest sends a zero destination and capacity
to query the UTF-8 byte length. Return `-1` for missing or `0` for empty.
For a positive length, the guest calls again with a destination byte
address and capacity. Write at most that many bytes, without a terminator,
and return the same length. The guest checks the count. The host must
refresh its memory views because allocation can grow linear memory.

Reachable file operations import `goo.read_file(path, offset, limit,
destination, capacity)` or `goo.write_file(path, data, append)`. All
arguments and results are `i32`. Paths, data and offsets are pointers
to length-prefixed bytes. Decode paths as UTF-8 and offsets as signed
little-endian integers. For a read, return the byte count on a zero
destination and capacity. On the second call, fill exactly that capacity
or return an error. A zero-length result needs only the first call.
Return **negative** errno for either read failure. The guest checks the
limit, the 16 MiB cap and the second count. A write uses one call, with
`append` set to 0 for replacement or 1 for append. Return zero on success
or **positive** errno on failure. See the [host tests](../tests/wasm/files.rs).

Instantiating a module leaves the application idle. A program exports `_start()`, which calls `main` and discards its result. The `main` export itself returns the declared result. A library has neither entry point. Both forms expose the following facilities.

| Export | Contract |
| --- | --- |
| `memory` | Linear memory, with little-endian 32-bit words |
| `goo_alloc(bytes)` | Allocate space at a four-byte-aligned address and return its pointer |
| `goo_collect()` | Run a collection and return the count reclaimed |
| `goo_live()` | Count tracked objects including objects awaiting collection |
| `goo_release(pointer)` | Drop one host reference to a returned value |
| `goo_reset()` | Reclaim dynamic storage, invalidating all dynamic pointers |
| `pub fn` | A function under its source name, with one Wasm value per parameter and zero or one result |
| `pub const` | An immutable global containing an `i32`, `f64` or static data pointer |

Allocate host inputs with `goo_alloc`. Write a string's UTF-8 byte count at the returned address and its bytes at address + 4. Refresh buffer views after a call that might grow memory. An exported pointer to a managed result stays live until the host calls `goo_release` once per returned reference or resets the heap. Release the outer result only. Its nested objects stay live while reachable. Static pointers and `goo_alloc` buffers ignore release. Reuse host input buffers once the program has finished reading them. When the initial host storage fills up, later host buffers can contribute to `goo_live()` even after `goo_collect()`. Compare against the count after allocating the inputs. Copy results before `goo_reset()`. Treat static data, including public string constants, as read-only. A trap skips normal cleanup. A host can reset the heap or instantiate a fresh module after a failed call.

## Value representation

These layouts describe the prototype. Prefer scalar public signatures for hosts that need a small interface. The host is responsible for keeping aggregate values well formed. The compiler erases generic type arguments.

| Goolang | WebAssembly | CPython |
| --- | --- | --- |
| `PyObject` | Requires a Python host | Original Python object reference |
| `Exception` and subclasses | [Class code](../runtime/src/exception.rs) in one word | Original exception object |
| [Python `Iterator<T>`](python.md#keep-python-iterator-items-typed) | Requires a Python host | Original iterator with each item checked when Goo consumes it in a loop |
| `i32` | Signed word | `int` |
| `int` | Pointer to byte count then signed, little-endian two's complement bytes | `int` |
| `float` | Public `f64`, pointer to 8 bytes within aggregates | `float` |
| `complex` | Pointer to two `f64` values, real then imaginary | `complex` |
| `range` | Pointer to length, start, stop and step as four signed words | `range` |
| `bytearray` | Pointer to octet count then raw bytes | `bytearray` |
| `memoryview` | Pointer to length, backing buffer pointer, byte offset and read-only flag | `memoryview` |
| `bytes` | Pointer to octet count then raw bytes | `bytes` |
| `None`, `()` | No public result, 0 in a value slot | `None` |
| `bool` | 0 or 1 | `bool` |
| `str` | Pointer to byte count then UTF-8 bytes | `str` |
| `[T]` | Pointer to element count then one word per element | `list` |
| `dict<K, V>` | Pointer to count then one pair pointer per entry in insertion order | `dict` |
| `set<T>` or `frozenset<T>` | Pointer to count then one word per distinct element in ascending order | `set` or `frozenset` |
| Tuple or struct | Pointer to fields in order | `tuple` in field order |
| Ordinary enum | Pointer to variant tag then payload fields | Tuple starting with the tag |
| `#[transparent]` enum | Layout of its payload or payload union | Plain payload for [checked alternatives](python.md#handle-optional-and-union-values) |
| Union | Pointer to tag then one payload word | Plain value for [checked Python unions](python.md#handle-optional-and-union-values), otherwise a tag and payload pair in bytecode |
| Function value | Pointer to table index then captures | Tuple of internal function and captures |

All variable byte counts are unsigned 32-bit values. For example, `int` value `255` has a count of 2 followed by `ff 00`. The high zero byte keeps the integer positive. [Integer byte conversions](primitives.md#integer-bits-and-bytes) let a program choose the width, order and signedness of bytes in a data file independently of this host layout. A `float` parameter or result crosses the host boundary directly, including public constants. Within a list, record or union it occupies one pointer slot. See the [native Python tests](../tests/python.rs) and [Wasm host tests](../tests/wasm.rs) for executable examples.

Supply exactly the declared fields of a [tuple](language.md#tuples-as-sequences), in order. Wasm reads the first field at offset zero and the next at offset four. There is no length word. CPython expects a native tuple of the declared size. On both targets, `len` uses the field count from the static type. A tuple slice uses the list representation. [Adding two tuples](language.md#concatenating-tuples) returns a tuple with all the left fields followed by all the right fields. Wasm copies the slots into one traced block. CPython keeps the original field objects in a new native tuple. Both targets keep referenced values alive after the original tuples are released.

[Repeating a tuple](language.md#repeating-a-tuple) uses the same flat layout. A count of one returns the source. Larger products share the original field objects. The [host fixture](../tests/fixtures/tuple_repeat.goo) repeats a list, byte array, view and closure together. A Wasm host can release the source after retaining the result. Each copy still refers to the same four values.

A [parameter pattern](language.md#parameter-patterns) still takes one host argument. Pass a pair as one tuple on Python or one pointer to the two fields on Wasm. Supply a value for each `_` position as well. An all-rest list pattern `[..items]` retains the original list. Leave the list unchanged while a saved callback can read it. The [host fixture](../tests/fixtures/fn_patterns.goo) returns a callback that retains fields from a tuple rest.

A [tuple argument](language.md#tuple-arguments) supplies fixed positional values at the call site. Passing a tuple without `...` uses one argument slot. Both targets retain the original field objects when unpacking. The [host fixture](../tests/fixtures/tuple_arguments.goo) constructs a new tuple from the original view and closure after changing one coordinate. A host can release the input and still use the returned fields.

A [named tuple rest](language.md#tuple-rest-patterns) keeps the original field objects. A whole rest returns the original value. A nonempty partial rest uses the tuple layout even for a single field. An empty rest uses unit, so a public function returning it has no Wasm result and returns `None` on CPython. The [host fixture](../tests/fixtures/tuple_rest.goo) extracts the list, buffer, view and closure from a longer tuple.

Supply ranges with signed 32-bit bounds, a nonzero signed 32-bit step and a length no greater than 2,147,483,647. A [bounded range expression](language.md#bounded-ranges) has the same layout as the constructor. Even an inclusive expression stores the exclusive stop. For views, use a contiguous, one-dimensional buffer of unsigned bytes (Python format `B`). A Wasm view offset is relative to the first octet after the buffer length. Use 1 for a read-only buffer and 0 for a writable buffer. The whole visible interval must fit within its backing buffer.

A sliced view keeps the same buffer reachable. Copy it with `bytes(view)` for an independent snapshot. Goolang produces a new byte array for each [`append` or `with_byte` call](primitives.md#adding-one-byte), index assignment, slice assignment or [concatenation](primitives.md#building-a-buffer-from-parts), including `data += view;`. A view of the previous value continues to read the same bytes. Ordinary concatenation can exceed the repetition limit below and requires memory for the combined result.

When [constructing bytes](primitives.md#integer-inputs-for-bytes) from integer elements, pass the declared input representation even when all values fit in a single byte. In Wasm a list of `int` still uses pointers to signed integers and a list of `i32` stores the words directly. Each selected integer must fit in `0..=255`. Both hosts can reject a range of more than 256 distinct selected values before allocating the result. Host byte arrays returned by `bytearray(input)` are independent of their input.

A dictionary pair is two words containing its key and value. Each key must be distinct. A host only writes the count and pair pointers. The Wasm runtime maintains an additional private index for dictionaries it constructs. Both kinds of sets have the same Wasm representation. Supply unique sorted elements. On CPython use exactly the declared outer collection type. Hosts are responsible for nested element types. [Dictionary and set updates](language.md#starting-with-an-empty-collection) produce new collections. A dictionary can share nested values for unchanged entries. Leave shared inputs unchanged while the program can access them.

Enum tags start at zero in declaration order. For `Result<T, E>`, `Ok` uses zero and `Err` uses one, even when `T` and `E` coincide. Closure layouts are internal to the compiled package. To invoke a returned closure from a host, pass it back to a public Goolang function such as [`recall`](../tests/fixtures/append_context.goo). Calls to public functions use ordinary wrappers. Name collisions with `memory`, `goo_alloc`, `goo_reset`, `goo_live`, `goo_collect`, `goo_release`, `_start` or Python-style double-underscore names are rejected for runtime exports.

The [failure propagation example](../site/examples/propagation.goo) infers
`Result<i32, NoneError>` for `advance`. The CPython instructions return
`42` on success and use `RAISE_VARARGS` on failure. The one-field tuple
holds `NoneError.message`. A Python caller passing `None` gets
`ValueError("n is None")`.

In Goo, `advance(None)` still has an error you can match or store.
Passing the whole result as an argument uses `BUILD_TUPLE 2` for the
tag and payload. A direct `advance(n)!` can propagate through the call
itself. Compare `direct`, `mapped` and `delayed` in the
[saved result example](../site/examples/saved_result.goo). Only the
last has to preserve a checked failure while the message prints.

### Union tags

A [transparent enum](language.md#transparent-enums) with several variants uses the tag order of its payload union. A field that covers several members can therefore match several tags. A variant with no fields contributes `None`. A single variant uses the payload directly.

`Option<T>` uses the layout of `T | None`. The singleton sorts last. For `i32?`, Wasm reads the pair `(0, n)` for a present integer and `(1, 0)` for absence. Adding `None` to a larger union preserves its present tags. `None?` collapses to the singleton itself.

Both Python hosts pass and return the active value for [supported unions](python.md#handle-optional-and-union-values). A bytecode export returning one nullable Goo payload, such as an opaque closure, also returns that value or `None` directly. The tag rules below apply to Wasm and to bytecode exports with other union types, such as unions of Goo records.

Read the `Union` member list in `goo ir` for the relevant parameter or result. The first member uses tag zero, the second uses one, and so on. A wider union can assign a different tag to the same type. Use the order shown in the signature, even when the names appear out of alphabetical order.

For example, [the host fixture](../tests/fixtures/union_tags/src/api.goo) declares `Beta | Local`. The name `Local` refers to `zoo::Alpha`. The first tag identifies `Alpha` and the second identifies `Beta`. A Python call to `tagged(True)` returns `(0, (1,))`. Passing that result to `widened` returns `(1, (1,))` because the larger union also contains `i32`. On Wasm read the first word for the tag and the next word for the payload.

[RFC 0095](../rfcs/0095-nominal-type-order.md) corrected the order of structs and enums with file-qualified names. If your host encoded tag numbers using an earlier build, compare the old and new signatures before exchanging values. Aliases and unused names in other files now preserve the relative order of existing members.

## Resource behavior

The WebAssembly backend packs calls with more than 999 arguments into an internal argument block. Public exports retain the one-value-per-parameter interface and therefore support up to 999 parameters. After reusing temporary slots, the backend rejects functions requiring 50,000 or more simultaneous local slots. A struct or a list can group a large set of inputs.

CPython collects native values. WebAssembly uses a non-moving mark-and-sweep collector. Every active call mirrors its registers in a root frame. Host buffers and retained results also keep objects alive. The collector follows potential pointers through aggregate fields, ignoring the payloads of strings, bytes and boxed numbers. An integer equal to an object address can delay collection. Allocations trigger collection when tracked bytes cross a threshold that adapts to the size of the live heap. Freed storage is reused within linear memory, which can grow up to 32,767 pages of 64 KiB. A host handling independent requests can use `goo_reset()` between requests.

The embedded evaluator allows up to 16 MiB of data per computed scalar. Both backends apply this limit to `int` arithmetic, counted buffer construction, [byte-array slice assignment](language.md#slice-assignment), repetition of text or bytes, interpolation, [formatted fields](language.md#reusing-a-format), [ASCII representations](primitives.md#ascii-representations), case conversion, [padding](primitives.md#padding-fields), [tab expansion](primitives.md#tab-stops), [translation](primitives.md#translation-tables), `to_bytes`, `int::from_bytes`, [integer formatting](primitives.md#integer-bases), [hexadecimal conversions](primitives.md#hexadecimal-bytes), replacement and join results, record and enum display, and the joined entries of a displayed collection. A magnitude can use up to 134,217,728 bits. Repeating text counts UTF-8 bytes. A [replacement count](../rfcs/0052-search-bounds.md) limits the number of matches that contribute to the checked output size. See [RFC 0012](../rfcs/0012-scalar-expansion.md) for the exact checks. This is a per-result limit. Total memory and execution time depend on the program and host. CPython's configured [integer string conversion limit](https://docs.python.org/3/library/stdtypes.html#integer-string-conversion-length-limitation) can restrict decimal output and input in bases other than powers of two. For example, this limit applies to base 36. Binary, octal and hexadecimal conversions are exempt. Arithmetic and the binary constant format do not use decimal strings. Program execution preserves the interpreter's process settings.

[Extension](../rfcs/0097-extend.md) can copy a compact range into a list or byte array. Both targets evaluate the two inputs and check the combined length before allocating the output. The limit is 4,194,304 elements for a list or 16,777,216 bytes for a byte array, including the original prefix. The result is a fresh outer collection even for an empty suffix. A saved view still reads the original buffer. [Insertion](../rfcs/0116-sequence-insert.md) uses the same limits as extension and places one element at the clipped position. [Removal](../rfcs/0119-sequence-remove.md) applies the same limits to its result. A list with 4,194,305 items fits if one occurrence is removed. A byte array with 16,777,217 bytes also needs a hit. Single-item `append` and ordinary concatenation keep their existing limits.

A [list repetition](../rfcs/0048-list-operators.md) can produce up to 4,194,304 elements. This is 16 MiB of Wasm element slots. Both targets check the element count before allocating. Empty inputs and nonpositive counts always give an empty result. Concatenation, repetition and slice assignment share nested values, including closures and buffers. List slice assignment checks the final length against the signed 32-bit limit. Allocating the result also requires enough host memory.

Saved [`enumerate` and `zip` results](../rfcs/0030-enumerate-zip.md) use the existing list and tuple layouts. Direct iterations generate rows as needed, including over large ranges. The [host tests](../tests/wasm.rs) retain an entire nested result across a forced collection and check that releasing it makes the entries collectible.

[Adjacent pairs](language.md#adjacent-pairs) use the same layout as two-column zip results. Two pairs that share a source entry keep that entry live through either tuple. The [host tests](../tests/fixtures/pairwise.goo) read the shared views and call captured functions after releasing the source list.

[`flatten`](language.md#flattening-one-level) produces an ordinary list. Both backends check for at most 4,194,304 elements before allocating a fixed-width result or appending a variable-length group. The [host fixture](../tests/fixtures/flatten.goo) collects entries from batches. The entries keep their closures even after the batches have been collected as garbage.

[`unzip`](language.md#collecting-tuple-columns) returns a Python tuple of lists or a Wasm tuple of list pointers. Keeping the tuple live also keeps all column entries alive. The [host fixture](../tests/fixtures/unzip.goo) separates a list of rows, releases the rows and calls closures from a column after collection. Results above 4,194,304 total list entries raise `AssertionError` on Python or trap on Wasm.

[Tuple truth](language.md#tuple-truth) yields a native Python boolean or a Wasm `i32` boolean. A direct test such as `bool(xs.pairwise())` can use the number of rows. If an explicit predicate visits a row, it still receives the complete tuple.

[Reduction](language.md#reducing-from-the-first-item) gives a nullable accumulator. An empty traversal yields `None`. The [host fixture](../tests/fixtures/reduce.goo) returns the selected entry with its original view and closure. Keeping the entry alive retains both after releasing the list.

[Predicate windows](language.md#taking-and-dropping-a-leading-run) preserve compact input ranges until a consumer needs a list. An exported `take_while` or `drop_while` result uses the ordinary list representation. The [host fixture](../tests/fixtures/predicate_windows.goo) selects entries containing memory views and closures. Retaining each output list keeps its entries live after the input is released.

[Scan](language.md#keeping-running-totals) returns a list with one slot for the initial value and one for each row. Both targets permit up to 4,194,303 input items after any windowing. They check the limit after evaluating the arguments and before allocating the result or invoking the step. The [host fixture](../tests/fixtures/scan.goo) keeps views and closures live through the returned list.

[Comprehensions](../rfcs/0023-comprehensions.md) grow a temporary list as entries pass their guards. Wasm keeps the current list and new item rooted during growth and returns the standard length-prefixed list. CPython appends to a native list. Dictionary and set construction use those entries, so repeated keys count toward temporary storage.

A single `split`, `rsplit` or `splitlines` can produce up to 1,048,576 fields. Use `split(sep, n)` or `rsplit(sep, n)` when only the first or last few fields matter. Wasm registers all fields with their list or [partition tuple](../rfcs/0051-splitting.md) so retaining the outer value keeps its fields alive. CPython checks large inputs before calling `splitlines`. Binary partition fields all have the receiver’s type, with views producing `bytes`.

Both targets turn direct self tail calls and some mutually recursive tail calls with the same argument count and result type into loops. Each function keeps its declared argument types at the host boundary. This optimization handles trailing returns, conditional branches and tail-position match arms outside user loops. Other recursion uses the host stack. Traps fail the current invocation. Use `Option` and `Result` for recoverable outcomes.
