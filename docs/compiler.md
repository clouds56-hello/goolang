# Working on the compiler

The Cargo package `goolang` supplies the `goo` binary and a Rust library. The compiler uses safe Rust. It emits both portable binary formats in process, with the small [WebAssembly host](../src/wasm/run.js) embedded for local execution. The [native target](native.md) delegates machine code generation and linking to Clang.

## Build and verify

Build from the repository root with a current stable Rust toolchain, Cargo, rustfmt and Clippy. To run the complete tests install Bun, Node.js with WASI Preview 1 support, and one of CPython 3.12, 3.13 or 3.14. On Linux the native integration tests also require Clang with C++ support, libstdc++, GNU binutils (`ar`, `ld`, `nm`, `objcopy`) and matching CPython development files. The test harness detects the selected test runtime's version. Production builds select an explicit bytecode format.

```sh
rustup target add wasm32-unknown-unknown
cargo build --locked
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
cargo test --locked
```

For [mixed Python modules](targets.md#choose-a-backend-for-one-function)
the [linker](../src/link/placement.rs) computes the host's reachable
functions with each marked body replaced by a call boundary. It follows
the original bodies separately for each backend, including callbacks,
then remaps function IDs and imports. The [Python emitter](../src/python/bundle.rs)
assembles the call adapters. `python::bundle_for` and `python::bundle_tests`
return bytecode, local libraries with filename suffixes and any extra
runtime requirements. `python::distribution_for` separates the Wasm
host when the wheel has no native code. The single-file APIs can emit
Wasm functions using the installed host. Native functions require a bundle.

For local execution, `build.rs` builds the [Wasm host](../wasm_host/src/extension.rs)
independently of the native archive. It embeds a PyO3 extension using
the stable CPython 3.12 ABI on Linux, macOS, Windows and selected BSDs
when the Rust target can build a shared library. A static-only compiler
target such as `x86_64-unknown-linux-musl` uses the
[installed host](python.md#distribute-python-and-wasm) for execution.
The compiler and the runtime share the same Rust
definitions for the signatures. Wasmi caches the compiled Wasm module.
The host copies out each result and resets the Goo heap before reusing
the instance. A failed call drops the instance. A later call creates a
fresh one from the same module.

On supported Linux hosts the compiler also embeds a native static archive.
The [native emitter](../src/native/emit.rs) lowers the linked IR to C11 and
passes it to Clang with floating-point contraction disabled. The
[collector](../runtime/src/heap/native.rs) uses logical addresses so managed
words have the same width on both Wasm and native hosts. Run the additional
native comparisons after building the debug and release compilers.

```sh
cargo test --locked -p goo-runtime --features native
GOO_TEST_NATIVE=1 cargo test --locked --test conformance
bun run scripts/reproduce.ts --native
```

Building the compiler also builds the [managed runtime](../runtime/src/heap.rs) for `wasm32-unknown-unknown`. The [build script](../build.rs) embeds three variants into `goo`. Packages that only use the collector get the smallest variant. The next adds scalar and collection operations. Reachable dynamic Unicode conversions and character tests that need property data select the version with Unicode tables. The [Wasm linker](../src/wasm/managed.rs) merges runtime and application sections, adjusts call indices for optional WASI and Goo host imports and shares the indirect call table. Users building the two portable formats need only the compiler.

The three Wasm variants use the size-optimized `runtime` profile.
The native static archive uses the `native-runtime` profile at optimization
level 3. Its [logical address map](../runtime/src/heap/native.rs) resolves
an aligned word range within one managed allocation for each block of a
scan. The evaluator masks unaligned ends and counts the full words inside
the selected range. No pointer is retained after the callback finishes.
See the [corpus benchmark](native.md#measure-a-corpus-scan).

The [Wasm collector](../runtime/src/heap.rs) scans root frames and host buffers in place. It marks an object the first time a word points to its base address. Only marked objects with fields need a place on the work list. Repeated references and cycles add no more entries for an object. The allocation map stays intact until tracing finishes, so the collector can follow references without copying the objects' contents.

The [Bun verification script](../scripts/verify.ts) also checks source placement, indentation and local Markdown links. It runs the full suite once, then repeats the CLI, conformance, bytecode, native hosting, extension and kernel tests for each additional interpreter. On Linux, supply interpreters with matching development files and a configuration tool next to each interpreter. See [native Python hosting](native.md#host-python-in-a-native-executable) for the lookup rules.

```sh
bun run scripts/verify.ts
bun run scripts/verify.ts --release python3.12 python3.13 python3.14
```

Use `--offline` with a populated Cargo cache. Set `GOO_PYTHON` for a custom test runtime or give its path as a positional argument to the script. To run a single example during development, try `cargo run --locked -- run examples/parity`. Inspect generated code with `cargo run --locked -- ir examples/checkout`.

### Check the TileLang backend

The [tile tests](../tests/cli/tilelang.rs) check the compiler and target
selection without installing external libraries. To include the
[backend checks](tilelang.md#try-it), run with `--include-ignored`.
Set `GOO_TEST_NATIVE=1` for the Python extension and native executable.

```sh
cargo test --locked --test cli tilelang::
cargo test --locked --test cli tilelang:: -- --include-ignored
GOO_DEVICE=cuda cargo test --locked --test cli tilelang:: -- --include-ignored
```

The [row checker](../src/tilelang/schedule.rs) infers a last-axis view
from accesses. The [block checker](../src/tilelang/blocks.rs) matches
physical dimensions, tile origins, matrix products and output coverage.
Both use the [device types](../src/ir/tile.rs) and
[intrinsic contracts](../src/tilelang/intrinsics.rs). Each call checks
every read before recording writes. A matrix product reads its
accumulator, so it requires an earlier write. A clipped pipeline may
execute zero times, so writes introduced inside it cannot initialize
buffers used after the loop. The [launch checks](../src/tilelang/blocks/limits.rs)
bound scratch size during checking and again at the requested dimensions
for each candidate. See the [type and effect tests](../tests/cli/tilelang_types.rs).

A tile kernel has two views in the compiler.

- `goo hir` retains the expanded Goo syntax and spans for each
  `TileVariant`. A scratch allocation keeps its symbolic extent names.
  Each buffer intrinsic has direct `effects` in operand order.
  `goo tile --emit schedule` lists checked operations with the selected
  tile constants. `goo tile --emit plan` exposes the buffer table,
  region offsets and access modes as [JSON](../rfcs/0319-typed-tile-buffers.md#compatibility).
- `goo mir` and `goo ir` show the generated host launcher. Its `TilePlan`
  load names an entry in the linked `tiles` or `tile_specializations`
  table. For example, `tile.plan @rms_norm` loads a Python object.
  Both host emitters store the checked data for reachable plans as
  JSON bytes. Module setup decodes each plan once. The Goo adapter
  receives the object and prepares the device program on first use.

Device selection still depends on the actual tensors. The module
caches compiled kernels separately from its plans. Inspection and
execution share the [row](../src/tilelang/runtime.goo) and
[block](../src/tilelang/blocks.goo) builders.

The [schedule checker](../src/tilelang/parameters.rs) instantiates each
set of tile constants and checks the tensor layout. The
[specialization tests](../tests/cli/tilelang_parameters.rs) cover
lexical lookup, fixed calls and target selection. On CUDA the
[execution checks](../tests/fixtures/check_tile_parameters.py) use real
kernels with controlled event times to verify median selection, ties,
failed comparisons and cache reuse.

The [block tests](../tests/cli/tilelang_blocks.rs) inspect the checked
plans, TIR, CUDA and AscendC. The [interval tests](../tests/cli/tilelang_bounds.rs)
check empty and clipped loops and run the attention tuning choices.
The [tensor checks](../tests/fixtures/check_transformer_kernels.py)
compare the Goo kernels with independent PyTorch expressions and check
Byte LM gradients, weights and AdamW moments against PyTorch attention.

### Check the optional PyO3 runtime

The [extension](../python_runtime/Cargo.toml) is a separate Cargo
workspace member. The default build and browser compiler omit it. Run
the following with a matching `GOO_PYTHON` to check the wheel together
with the standalone fallback. The directory passed to the test contains
the installed `_goo_runtime` package.

```sh
uv build python_runtime --wheel --out-dir target/python_wheels
uv pip install --target target/python_host target/python_wheels/goo_python_runtime-*.whl
GOO_TEST_PYTHON_RUNTIME="$PWD/target/python_host" cargo test --locked --test python optional_i32_runtime
```

The same `abi3` wheel works on the supported GIL-enabled CPython versions
on the same platform. See [wrapping addition](python.md#accelerate-wrapping-addition)
and [CUDA launch caching](tilelang.md#optional-cuda-launch-helper) for the
lookup rules. With PyTorch, TileLang and a CUDA device, exercise both a
warm launch and the cases that must return to the Goo adapter.

```sh
GOO_DEVICE=cuda GOO_TEST_PYTHON_RUNTIME="$PWD/target/python_host" \
  cargo test --locked --test cli -- tilelang::blocks::run_transformer_kernels --ignored
```

### Check Python wheels

The [wheel writer](../src/wheel.rs) uses a [separate engine](python.md#distribute-python-and-wasm)
for portable Python and Wasm packages. The [distribution tests](../tests/cli/wasm_distribution.rs)
check the guest bytes, import behavior, dependency conflicts and local
execution. For a native wheel the compiler checks the
selected release against the `Python.h` used by Clang. The
[CLI tests](../tests/cli/wheels.rs) rebuild from different directories
and [inspect the archive](../tests/wheel_contents.py), including every
file size and SHA-256 digest in `RECORD`.

Run the [installer checks](../tests/wheel_install.py) on Linux with a
CPython that can create virtual environments with pip. Set `GOO_PYTHON`
to its absolute path. The first test removes the source package before
running the same client with each target. The second inherits PyTorch
from the host and compares CPU training with and without Goo kernels.
The third test needs Clang with NVPTX support and checks the CUDA
wheel tag, embedded PTX and scalar calls on the CPU.

```sh
cargo test --locked --test cli -- wheels::install_in_fresh_environments --ignored
cargo test --locked --test cli -- wheels::install_training_modules --ignored
cargo test --locked --test cli -- wheels::cuda_build_tag_and_cpu_import --ignored
```

### Compare example binaries

Build both profiles before running [the example comparison](../scripts/reproduce.ts). The script uses the binaries under `target/debug` and `target/release`. It takes the same interpreter paths as `verify.ts`. Without arguments it uses `GOO_PYTHON` or `python3`.

```sh
cargo build --locked
cargo build --locked --release
bun run scripts/reproduce.ts
bun run scripts/reproduce.ts --debug-root ../clean-goo python3.12 python3.13 python3.14
```

The last command uses the examples and debug compiler from another checkout. Build the debug compiler there first. Both checkouts must contain the same examples. A package counts once even if it has several source files. Nested packages, libraries and loose `.goo` files are discovered independently.

The script compares Wasm and all three CPython formats byte for byte in a temporary directory. It runs the matching application files on Bun, Node.js and each supplied Python interpreter and compares raw output. It also validates library modules, checks that Python libraries start quietly, compares the two test lists and runs `goo test -t both` with each compiler. Add `--native` to compare machine code and check the native application output and test reports. The first difference reports the example and byte offset. Files in existing build directories stay in place.

## Inspect typed expressions

Run `goo hir site/examples/add.goo` to see how the checker interprets the
same `a + b` in three functions. Each addition has a `Binary` node labeled
`Add`, with its two operands in source order.

| Function | Expression type | Dispatch | Meaning |
| --- | --- | --- | --- |
| `add` | `PyObject` | `python` | Dispatch through the operands' Python operators |
| `add_integers` | `int` | `primitive` | Add with arbitrary precision |
| `add_i32` | `i32` | `wrapping_i32` | Keep the signed low 32 bits of the sum |

The [high-level intermediate representation](../src/hir.rs) describes
expanded source. A node's `ty` is the value it produces. An implicit
conversion adds `coerced_to`. A resolved Goo call points to its declaration
in `functions` through `target.declaration` and records its type arguments.
The parameter type `dynamic` marks an omitted annotation. Inside that
function the parameter is a Python object. A missing result annotation that
implicitly returns a Python object sets `implicit_python_result`.

Run `goo hir site/examples/dispatch.goo` or open **Multiple dispatch**
in the playground. The `render(reading)` call has `dispatch` set to
`multi`. Each entry in `alternatives` identifies a declaration and
its generic arguments. Select a signature in the typed tree to find
its source. A known, unambiguous input still has a single `target`.
In `goo mir site/examples/dispatch.goo`, follow the tag tests to the
three calls to `render` and their shared `str` result.

The [call planner](../src/check/calls/direct/dispatch.rs) checks union
members before lowering. It can remove a branch when every member selects
the same specialization. For [live Python objects](python.md#dispatch-on-python-objects),
`matches` tests the original operand and `issubclass` compares matching
classes. A missing or ambiguous choice can reach a `#try` handler.
The selected branch prepares the inputs and evaluates required defaults.
The other implementations never run.

The `files` map translates a span's file index to a source path. Offsets
are UTF-8 bytes with an exclusive end. A macro can reuse the same span
in different expressions. The inspector records each occurrence separately.
The `type_requirements` entries refer to the original declarations and
separate written requirements from inferred ones.

Use `goo mir` and `goo ir` to follow a function past checking and linking.
Its index in both listings is `linked_function` in HIR. A null index means
the linker removed the body. The CPython
bytecode view shows target choices such as the automatic call to
[the wrapping addition helper](python.md#accelerate-wrapping-addition).

Rust callers can request both views with `Package::check_with_hir()`.
The [inspector](../src/check/inspect.rs) records decisions from the last
checker pass, including any second pass for generic requirements. Ordinary
builds skip this recording. See [RFC 0296](../rfcs/0296-typed-hir.md).

## Typed SSA MIR

Run `goo mir site/examples/ssa.goo` or open **Branches and loops** in the
playground. Each `%` number has one definition in its function. The type
appears next to that definition. The two arms of the `if` pass different
values to the same block, much like a phi instruction. The loop header
takes two arguments, the current number and the accumulated sum. Follow
the `goto` at the bottom to see both values change together.

```text
  bb1:
    %6: i32 = const 2
    goto bb3(%6)
  bb2:
    %7: i32 = const 1
    goto bb3(%7)
  bb3(%8: i32):
```

Every build uses the [mid-level intermediate representation](../src/mir/mod.rs)
to track checked values before the compiler reuses local slots. The checker
records HIR separately when you request source information. `env` is the implicit
closure environment. `word` denotes an internal value with an erased
representation. Square brackets on a block header mark a value supplied
by a successful invocation, Python entry or exception handler. An
`inactive` value on an edge stands for a guarded temporary that has no
payload along that path. It produces no machine load.

Try `goo mir site/examples/saved_result.goo`. In `delayed`, `read` runs
once. The two writes precede `branch_result`. Only the error arm executes
`propagate_err`. The other arm reads the success payload. Inside a protected
region an `invoke` also has an unwind edge for runtime exceptions. A Goo
`Err` travels on the normal edge until the program inspects it.

`goo mir --json` exports the complete graph. Rust callers can use
`Package::check_with_mir()` to get `(ir, hir, mir)` from one check.
MIR and IR include reachable generated helpers. Tail recursion can add
worker functions at the end of the IR listing. Select **Raw JSON** in
the playground for the complete listings. See [RFC 0303](../rfcs/0303-ssa-mir.md).

## Compilation path

1. [Package discovery](../src/package.rs) finds the enclosing manifest and sorts member paths for reproducible diagnostics. The [lexer](../src/lexer.rs) and [parser](../src/parser.rs) process each file independently. The [binder](../src/package/imports.rs) resolves the package's imports before [macro expansion](../src/macros.rs) replaces applications with ordinary syntax.
2. [Resolution](../src/resolve.rs) groups all declarations before looking up a single body. A dependency graph orders aliases, default types and constants, detecting cycles with an explicit stack. Each caller sees its own declarations and the names it explicitly imports. Function IDs follow names and signatures, so source reordering preserves generated code.
3. The [checker](../src/check/mod.rs) checks every body, resolves overloads, infers generic arguments, checks match coverage and lowers expressions to [structured intermediate code](../src/ir.rs). Closures become functions with explicit environments. All program targets share the same branches, loops and early returns. The [loop checker](../src/check/loops.rs) tracks exit targets in lexical order. Each `break` value goes through the ordinary expression checker and into a common result register before the branch. A loop with no value-producing exit has the internal bottom type.
4. The checker reserves [comparison and display helpers](../src/check/generated.rs) before expanding their fields. Recursive types can refer to their own helper and repeated comparisons share a single definition.
5. The [linker](../src/link.rs) retains functions reachable from exports and the entry point. Test mode selects only the matching tests as roots. The [MIR builder](../src/mir/build.rs) splits each retained function into basic blocks. [SSA construction](../src/mir/ssa.rs) inserts live block arguments and renames definitions along the dominator tree. The [verifier](../src/mir/verify.rs) checks the graph before and after [optimization](../src/mir/optimize.rs).
6. [Structured lowering](../src/mir/lower.rs) assigns virtual locals and emits moves for block arguments. The [tail-call pass](../src/link/tail.rs) rewrites eligible recursive calls into loops and preserves argument values through parallel assignment. The [local allocation pass](../src/link/locals.rs) reuses slots for temporaries with disjoint lifetimes, keeping loop inputs live across each iteration.
7. The [WebAssembly emitter](../src/wasm/mod.rs) selects runtime helpers, lays out static data, and encodes functions and exports. The [CPython emitter](../src/python.rs) assembles versioned instructions and serializes the module as a standalone `.pyc`. The [native emitter](../src/native/mod.rs) builds executables, C libraries or CPython extensions. See the [target guide](targets.md) for host interfaces and limits.

For [generic collections](../rfcs/0294-type-requirements.md), the
[resolver](../src/resolve/requirements.rs) first follows type applications
through fields, variants and interface signatures. The [checker](../src/check/requirements.rs)
records the selected calls, references and type uses while lowering.
A queue propagates each required key position back to its callers once,
including across cycles. When key kinds are required the checker lowers
again with the solved capture positions. The first lowering suffices
for a package without generic keys.

The key kinds follow interface method tables in the closure environment.
Each generic function still has a single body. Wasm and native code use
the tag to select the same evaluator operation as a concrete collection.
CPython uses ordinary container operations. All targets share the NaN
checks. The [IR contracts](../src/check/contracts.rs) keep source
parameter names independently of the functions selected by the linker.
In `goo ir`, each `type_requirements` entry separates `declared` and
`inferred` types. Its `signature` includes both. For a reachable
function, `function` indexes the linked `functions` array, so a viewer
can match each overload. A data type or a function whose body was
removed keeps its signature without an index.

When a tail call builds and immediately invokes a known closure, the
loop carries its environment along with the new argument values. This
preserves key kinds and interface methods across recursive calls.
Mutually recursive helpers with the same result type can take different
numbers of arguments. The private loop uses the widest signature and
only shorter entry wrappers supply padding. The linker limits this
expansion to 16 arguments. Equal-width calls need no padding.

Each [span](../src/diagnostic.rs) carries a file index, two UTF-8 byte
offsets and a macro expansion context. Source text uses context zero.
The [template walk](../src/macros/walk.rs) gives each invocation a fresh
context for its local bindings. A substituted argument or function body
retains its original context. This lets a template define `value` even
when the caller passes a variable named `value`. Diagnostics follow the
invocation locations back to the caller. HIR reports expansion contexts
on generated syntax. Linked IR and executable artifacts omit them.

For a [Python call or attribute read](python.md#read-python-type-information),
the [signature resolver](../src/resolve/pyi.rs) looks for a member
on the receiver's [named view](python.md#give-a-python-object-a-named-view),
then a `#[pyi]` signature in the file where the operation occurs.
A view records its nominal Goo name and the Python class path.
The name distinguishes overloads and cached `Self` results. Both
hosts use the class path for runtime instance checks.

The [Python reader](../src/resolve/pyi/reader.rs) uses RustPython's
parser to collect module bindings and annotations. It reads only
requested modules and limits source size, token counts and nesting.
A [constructor scan](../src/resolve/pyi/reader/constructed.rs)
collects direct field assignments and rules out shadowed names
and competing writes. Lookup verifies the callee is a class and
that the receiver uses the corresponding initializer.

The [lookup code](../src/resolve/pyi/sources.rs) follows re-exports
with a finite search budget and caches modules and signatures per
package for the current compilation. A missed lookup leaves the call
dynamic. The type search uses no interpreter or environment variables.

For a [Python loop](python.md#keep-python-iterator-items-typed),
the checker and the comprehension preview share the same item
lookup. A typed iterator records its item type alongside its Python
class. The [loop builder](../src/check/calls/iteration.rs) emits the
item check after the private exhaustion test and before pattern
binding. The [linker](../src/link.rs) includes any Python classes
needed for the item check at the loop site. Passing an iterator
through a boundary requires only the iterator class.

The [protocol resolver](../src/resolve/protocols.rs) checks each annotated
method and records its written name under the declared role. Receiver
lookup follows this mapping before checking visibility. The
[operator checker](../src/check/operators.rs) specializes the selected
signature with the receiver's type arguments and emits a direct call.
When a type defines private equality, the checker also considers the
calling package when sharing generated comparisons of containers.

The [kernel checker](../src/check/kernels.rs) validates every marked function before linking, including unused definitions. It checks for unsupported operations and cycles in the call graph. The [kernel emitter](../src/native/kernels.rs) specializes a scalar body for binary32 and binary64 arithmetic. It generates CPU loops for the native library and extension, and device entry points for the LLVM NVPTX backend. The [kernel guide](kernels.md) covers buffer formats, CUDA profiling and PyTorch comparisons.

The [row sum emitter](../src/native/kernels/sum.rs) evaluates a scalar contribution directly in the accumulation loop. A GPU warp covers one row and combines the partial sums using [warp shuffle instructions](https://docs.nvidia.com/cuda/cuda-programming-guide/05-appendices/cpp-language-extensions.html). A CPU loop uses the same tree. Both versions write only the final sum. The derivative reads an upstream value for the row containing each element.

The [context checker](../src/check/contexts.rs) evaluates a manager
once. For a Goo value it uses the same [call lookup](../src/check/calls/protocol.rs)
as a custom loop source. A cleanup-only hook emits `enter` followed by a `Finally`
instruction containing the body and the checked `exit` call. The
[local allocator](../src/link/locals.rs) keeps cleanup operands and
temporaries live across the body to protect pending results. The
[Wasm emitter](../src/wasm/code.rs) and [native emitter](../src/native/emit.rs)
call each exit as control leaves its scope. Pure Goo code needs no
Python runtime.

An [exit with a status](../rfcs/0301-context-outcomes.md) temporarily
changes the destination of a failure. Its input error type applies
inside the body. Only its output error type contributes to the
enclosing result. HIR records the selected `Enter` and `Exit` calls
alongside the manager and body, including concrete type arguments.
The [transfer checker](../src/check/contexts/transfers.rs) uses a
single-pass loop when several paths need a common exit. Propagation
stores the checked error directly. An outward control transfer saves
its destination and any value until the hook succeeds. An explicit
return of an existing `Result` still needs a tag test. A status hook
runs after the protected body. `Outcome<E>` keeps a checked failure
separate from an exception. A `Result<(), E>` hook receives only the
exception classes admitted by `E`. Other exceptions bypass the hook.

The [exception checker](../src/check/exceptions.rs) lowers `#try`
to `Catch` with a filter, protected body, exception register and
handler. Immediate `!` can route the exception straight to its
checked failure destination. A value use preserves the outer `Result`.
Wasm uses [a private tag](../src/wasm/exceptions.rs) across direct and
indirect calls. Unwinding releases skipped GC frames. Native code
restores the saved frame depth before entering a handler. For both
portable targets the evaluator reports failures in the low word
with a zero high word. On success the high word is one.

For a `PyObject` manager the checker retains the `With` instruction
and allows fallthrough after suppression. The
[Python context emitter](../src/python/emit/contexts.rs) tracks the
active managers at each loop header. It emits normal exits for the
scopes a transfer leaves and records the innermost exception handler
for each range of instructions. Only Python managers keep their exit
callables on the evaluation stack. The assembler writes the exception
table after resolving jump widths. [Native contexts](../src/native/contexts.c)
save the root frame depth, restore it on a handled failure and use
the [CPython exception API](https://docs.python.org/3.14/c-api/exceptions.html)
to preserve the active exception. Nested extension calls have their own
error boundaries.

The [callback checker](../src/check/python.rs) emits one adapter per
Goo function type and passes the original closure in slot zero. The
linker follows `PythonOp::Callback` references before choosing helpers.
Bytecode binds the closure to a positional-only function with
`functools.partial`. A [native callback](../src/native/callbacks.c)
keeps the module imports, an immutable [heap snapshot](../runtime/src/heap/native/callbacks.rs)
and the captured Python objects together in a tuple that Python can
trace. Logical addresses preserve shared blocks during restoration.
Each [entry](../src/native/guard.c) isolates the calling thread's
heap and exception handlers and restores them on success or failure.

The [reverse-mode pass](../src/native/kernels/grad.rs) follows calls from the differentiable exports. It records branch choices and required operands in per-element temporaries while replaying the forward computation. Each return transfers control to the corresponding point in the reverse pass. An assignment consumes the destination's adjoint before adding contributions to the inputs. This keeps mutable bindings and reused local slots independent. The [PyTorch interface](../src/native/kernels/autograd.c) saves tensors on the host graph and dispatches the compiled product. A [CUDA context](https://docs.nvidia.com/cuda/cuda-driver-api/group__CUDA__CTX.html) can be absent on a backward worker. In that case the launcher pushes the context for the call and pops it before reporting any driver error.

The linker visits the entry point and exports in signature order, then follows calls and closures breadth first. It keeps reachable declarations in signature order and places generated functions after them in order of discovery. An unused function can request a shared comparison, display or method helper during checking. That request has no effect on the order of linked helpers. Their names use the linked function index, as in `$lambda2`. The `$` prefix keeps compiler-generated labels distinct from source names in the IR, Wasm name section and Python tracebacks. The [order tests](../tests/order.rs) compare application and test binaries before and after adding an unused module.

The binder qualifies declarations that share a name across files. After tracing calls, the linker [chooses private function labels](../src/link/names.rs) using only reachable declarations. Two live functions called `score` in separate files retain their paths. When only one survives, it keeps the same label and position as in a package without the other declaration. Overloads in one file share a label. Member functions use the same rule for their owner. Public exports and selected tests keep the names used for host lookup and filtering.

For a [struct or enum name](../src/types/name.rs), type comparison uses the declaration name with its dependency prefix. Only namesakes in the same package need the defining module path as a second key. The compiler shares this identity across substitutions. It applies recursively when sorting [union members](targets.md#union-tags) and overloaded signatures. A file qualifier added for lookup or display leaves the identity unchanged. The linker retains both defining file paths for two reachable methods with the same owner spelling and method name, including when one owner is public.

The parser records each `impl` function with its owner and block parameters. The resolver keeps the type’s member names separate from package names and checks the defining package before accepting an implementation. The [call checker](../src/check/calls/targets.rs) substitutes an alias’s type arguments into the signature, then binds the function’s own parameters. A projection changes the types visible at a call site. All aliases use the same function body and identifier. Package exports remain the only host entry points.

[Public overload groups](../rfcs/0104-public-overloads.md) use the same candidate lists as private overloads. The [file binder](../src/package/imports.rs) checks free group visibility before processing imports. That keeps the first declaration from determining a mixed group's access. The [resolver](../src/resolve.rs) checks visibility again when joining methods from separate implementations or processing a syntax module directly. Only ordinary public functions in the root package set `Signature.public` for a host build. A source group cannot displace a same-named host wrapper. The [linker](../src/link.rs) retains the candidates reachable from the selected entry points.

For [tuple arguments](language.md#tuple-arguments), the parser inserts the fields of a direct tuple literal into the positional argument list. The [checker](../src/check/calls/spread.rs) gives each computed field its own temporary outside lexical scopes. The source instructions run at the first field read, after all earlier arguments. The [preview](../src/check/related.rs) uses the same argument positions for result hints and receiver lookup.

A guard can project a union into a narrower type on the surviving path. The checker verifies the actual projection before evaluating the next spread. A `break` in a spread can depend on the type established by an earlier argument. The loop checker postpones that decision until the source reaches its written position. See the [order and exit tests](../tests/conformance/tuple_arguments.rs).

For a [receiver method](../rfcs/0057-receiver-methods.md), the parser gives `self` the current `Self` type. The [resolver](../src/resolve.rs) checks that overloads agree on whether they take a receiver. The [call checker](../src/check/calls/uniform.rs) uses the first positional argument’s static type to look for a receiver method in either spelling. The fallback searches lexical bindings and file imports. The prelude can consume a traversal directly or pass an ordinary receiver to a method. The [argument checker](../src/check/calls/direct.rs) reuses the receiver register and calls the same function as a type-qualified call. Named arguments still refer to their original parameter positions. The [preview](../src/check/related/arguments.rs) reuses ordinary evidence for a known first argument and remembers failed reads, so generic calls can share one bounded traversal of a wide input.

Receiver lookup can establish that a value is a list without knowing its element type. For instance, an unrelated `serve(self)` method must leave the expected element type available to `serve({ [b"tea" for _ in range(2)] })`. If the program indexes that list, the element might have a method of its own. The [type preview](../src/check/related.rs) defers that decision to ordinary checking. It follows [lexical scopes](../src/check/related/scopes.rs) inside blocks, branches and nested expressions, including names shadowed by a pattern whose input is still unknown. The same projection follows callbacks chosen by branches or loop exits. A type parameter left open for context is distinct from a component that might hide a concrete method. Only fully resolved types can become hints for ordinary checking.

When several overloads fit the argument count and labels, [receiver lookup](../src/check/related/receivers.rs) can carry the possible struct and enum names through a generic wrapper, a binding, a branch or a projection. A type parameter with no known owner keeps the decision open. The checker skips a member only when all possible owners rule it out. These names never select an overload or supply a type hint. This distinction keeps the integer width of a nested callback stable when a different file adds an unrelated method or callable field.

A [named callback](../src/check/calls/references.rs) uses the visible declarations and the expected function type. The checker infers unbound parameters from the inputs and any known result, then compares the specialized signature exactly. It checks the best match against every other match using the same parameter relation as direct calls. The [read-only preview](../src/check/related/callbacks.rs) can recognize a function before it can select a signature. This keeps unrelated methods from forcing an early read of the first argument. See the [callback tests](../tests/conformance/named_callbacks.rs) for examples with later arguments, shadowing and defaults.

A [prelude callback](../rfcs/0111-prelude-callbacks.md) uses the same expected signature. The [checker](../src/check/calls/prelude.rs) gives each input an internal parameter and checks a call to the selected operation with receiver lookup disabled. A known result must match exactly. The [preview](../src/check/related/callbacks.rs) uses the same parameter types in a temporary scope, which lets an earlier argument use the callback's result type without emitting any code. The [generated functions](../src/check/generated.rs) share one private body per operation and signature, including the result type for constructors such as `list`.

An [exit in a literal](../rfcs/0130-literal-exits.md) contributes no element type. The [literal checker](../src/check/data.rs) keeps contextual or previously inferred types, and a selected result can still supply context until the first item with a value. The [dictionary checker](../src/check/collections.rs) also keeps key evidence independent of value evidence.

For a [literal selection](../rfcs/0106-literal-selection.md), the [checker](../src/check/context.rs) follows the index and numeric field expressions back to the literal. The [preview](../src/check/related.rs) first preserves any independently inferred type that satisfies the consumer, including evidence from a later item. A selected expression can use the expected type to fill holes or choose a literal representation. Check the rest of the collection against its first value and apply any union conversion at the lookup. Keys and unselected tuple fields get their own checks. The generated operations keep the original evaluation order.

A [bound method](../rfcs/0058-bound-methods.md) becomes a closure with one captured value. The [generated forwarding function](../src/check/generated.rs) reads that receiver from its environment and passes it at argument zero of a direct call. The compiler generates one private function per selected method and reuses it across instantiations. Plain field reads keep precedence. The linker prunes unreachable methods and forwarding functions.

For a [record update](../src/check/data.rs), the checker first looks for concrete type arguments in the surrounding context or the base. The [read-only preview](../src/check/related/scopes.rs) follows block bindings, branches and patterns under the same work limit as other literal inference. Each block extends a single local scope. Ordinary lowering evaluates the explicit fields and then the base, reads just the missing fields and packs the result in declaration order. An update with no explicit fields returns the base directly.

The [parser](../src/parser.rs) recognizes `<<=`, `>>=` and `**=` by looking for an adjacent equals sign in a statement. This leaves the closing angles of `Option<Option<T>>` available to the type parser even when the initializer follows immediately.

The [assignment checker](../src/check/assignment.rs) snapshots a mutable local before lowering an index or a pair of slice bounds. A compound update reads the current element before evaluating the right operand. Dictionary insertion uses the existing [table operations](../src/check/collections.rs). The [Wasm sequence evaluator](../runtime/src/evaluate/sequence.rs) copies the outer list into traced storage or copies a byte array into an atomic buffer. The [CPython emitter](../src/python/emit.rs) updates a fresh native copy with an integer index or a slice.

[Slice assignment](../src/check/sequences.rs) shares the interval checks used by reads. The checker lowers the replacement before checking the bounds, then compares its length with the capacity remaining after removal. This avoids overflowing intermediate sums. Wasm copies the prefix, replacement and suffix into one result. A view supplies an offset into the underlying buffer. CPython applies `__setitem__` with a native slice to the copy.

The [list operators](../src/check/list_ops.rs) check the type of each operand and preserve its evaluation order. Repetition compares the count with the limit divided by the nonzero length before converting an arbitrary-precision count to `i32`. The [Wasm helpers](../src/wasm/runtime.rs) copy slots into traced storage. Repetition doubles the filled prefix and copies any final partial block. The [CPython emitter](../src/python/emit.rs) uses native addition and multiplication.

For [binary operators on buffers](../rfcs/0094-binary-operators.md), the same checker identifies where a byte literal can take its result type from the caller. In `a + b` that path goes through `a`. In `a * b` it goes through the repeated sequence. A suffix view uses [`Op::ConcatView`](../src/ir.rs). The Wasm helper checks the offset and remaining length before allocating a single result. It copies the prefix and the visible slice directly. CPython uses ordinary addition on the native view, even for `+=`, so other references keep the previous buffer.

For [binary transformations](../rfcs/0101-binary-result-context.md), the [uniform call checker](../src/check/calls/uniform.rs) selects a built-in before using the [result type](../src/check/text.rs) to infer an array receiver. A direct split index or partition field supplies a `Hint::Shape`. A user function or method sees only ordinary argument and result context. A [preview](../src/check/related.rs) checks the receiver in its lexical scope, including bindings in a block or loop. [Slices](../src/check/sequences.rs) and binary operators use the same preview. The ordinary checker then evaluates the expression once and verifies all stored types.

The [sequence update checker](../src/check/calls/updates.rs) checks for a receiver method or callable field before giving a byte literal the array type. For `append` and `insert` on lists, a unique result type reaches the receiver first. When a list has missing element types, the [same code as value search](../src/check/calls/values.rs) can use an item to fill them. If this requires checking an overloaded argument, the checker saves the instructions and emits them after the receiver. For instance, `{ log(); [] }.append(load(3))` still logs before it loads.

[Insertion](../rfcs/0116-sequence-insert.md) keeps any saved item instructions until after the position. A stored list or array uses the slice operation with one replacement item and equal bounds. A direct traversal checks the output length before it reserves space. The compiler emits one check at the start and one after each row, so even an empty traversal receives the item exactly once.

The [update checker](../src/check/calls/updates.rs) resolves receiver members before choosing between positional and [keyed updates](../src/check/calls/keyed_updates.rs). A bounded preview keeps known key and value types separate, including the signatures of typed callbacks. For an empty component, the checker looks for a unique collection type in the result context or checks the corresponding argument in a saved region. It emits that region at the argument's position so effects still occur in the order receiver, key, value. The same preview can carry an insertion's result into a later update or lookup. See [RFC 0118](../rfcs/0118-keyed-updates.md).

For [removal](../rfcs/0119-sequence-remove.md), the [checker](../src/check/calls/removal.rs) finds a list item's first equal position or searches a byte array for a checked octet. Both searches return `-1` on a miss. A hit replaces the matching slice with an empty sequence. A miss replaces an empty slice with another empty slice so the result is still a fresh copy. A direct traversal pushes rows into one output list and stops comparing after it skips the first match. Both paths allow an extra input item when removing it brings the result within the size limit.

The [extension checker](../src/check/calls/extend.rs) can keep both operands as traversals. It checks the final length before allocating the result, even when the prefix is a reversed range. If checking the second operand supplies a missing element type, the checker saves that operand's instructions and emits them after the receiver. A partial list or tuple hint can supply types for individual columns of a `zip`. Only complete types reach a function signature.

For two compatible stored sequences, `extend` uses the existing concatenation operations. For a stored prefix and additional rows, `Op::ListWithPrefix` and `Op::ArrayWithPrefix` copy the prefix once. `append` uses the same operations with one extra slot. `Inst::Push` and `Inst::PushByte` fill private storage. The latter checks each byte before writing it. The [Wasm helpers](../src/wasm/runtime.rs) reserve the final capacity and copy the original contents with `memory.copy`. The [CPython emitter](../src/python/emit.rs) constructs a fresh native list or byte array, which can grow as it receives items.

The [byte constructors](../src/check/calls/buffers.rs) share the row writer with `extend`. A direct range with more than 256 selected values fails before allocation. The loop checks each selected value, including the conversion from `int` to `i32`. A stored `[i32]` uses `Op::BytesFromList` or `Op::ArrayFromList`. For a new private buffer, `Op::FinishBytes` produces immutable bytes. Wasm can reuse that storage and CPython constructs `bytes` from the native `bytearray`. Converting a caller's array still makes a snapshot. The [type preview](../src/check/related.rs) first looks for an established integer width. When a generic result needs a default it can try `i32` within the same preview budget.

For a [contextual callback](../rfcs/0134-contextual-callbacks.md), `ParameterDefault::Using` carries a name. The [direct call checker](../src/check/calls/direct.rs) retains inferred type arguments until a single overload wins. The [callback lookup](../src/check/calls/using.rs) uses the call's source span, tries the method on the first input and then applies ordinary lexical reference rules. An explicit callback bypasses that step. Both paths pass a closure in the same argument slot.

The [contextual result checker](../src/check/related/contextual.rs) considers omitted callbacks only after one call layout remains. It uses a read-only preview to match a callback's result once its inputs are known. A callback waiting for an input goes on a list for that type parameter. Binding the parameter returns its dependents to the queue. The existing preview and type size budgets bound this work. Argument previews let an outer constraint settle an overloaded reference. An independent receiver lookup considers the callback's own overloads first so that a method can take priority.

The [callback input preview](../src/check/related/arguments/inputs.rs) runs when an argument still needs a parameter type. It inspects later arguments in a copy of the known types. Written callbacks and omitted operations can wait for each other's results. Only evidence for missing inputs of the current callback reaches ordinary argument checking. An independently typed function value keeps its declared input types. This preview has its own budget so later literal inference retains its original allowance.

Only `ParameterDefault::Expression` reserves an initializer. The [default expression visitor](../src/check/generated/references.rs) accounts for implicit reads of earlier callbacks. It indexes optional callback names by resolved free function and by member name, including possible `iter` calls in loops. The visitor can conservatively include an unused input before it knows a receiver type. Lookup and visibility still apply when checking the initializer.

The [parser](../src/parser.rs) uses the token after a matching parameter list to distinguish an arrow expression from a lambda with a [declared result](../rfcs/0133-lambda-results.md). The latter keeps a type and a block in `LambdaBody::Block`. The [callback preview](../src/check/related/callbacks.rs) can read the result even when an input type is pending. The [checker](../src/check/calls.rs) verifies the annotation against any contextual result and checks the body with its own return target. The two forms use the same closure instructions.

The [callback context](../src/check/context.rs) carries an optional type for each parameter and for the return value. Blocks pass it to their tail and branches pass it to their results. The [preview](../src/check/related/callbacks.rs) can read an explicit parameter annotation on a later branch. It shares the 65,536-step budget across all missing inputs of a generic callback. When the budget runs out, ordinary source-order inference and its diagnostics apply. The [lambda checker](../src/check/calls.rs) resolves all input types before lowering the body. For [destructuring parameters](../rfcs/0050-lambda-patterns.md), reserve the environment and every argument register before projecting the first field. Each argument uses the same [pattern checker](../src/check/patterns.rs) as an ordinary `let` binding. A callback still receives one value per argument.

The [direct call checker](../src/check/calls/direct.rs) aligns each candidate's parameter types with the written arguments. When a single candidate remains and some type arguments are unknown, the [result matcher](../src/check/context.rs) uses the same structural inference as a constructor. A failed match discards all substitutions. For a reordered generic call, a [bounded preview](../src/check/related/arguments.rs) can infer a callback input from a parameter declared earlier but written later. A separate [argument preview](../src/check/related/peers.rs) looks for missing parameters in the current argument, including the receiver. It can combine repeated positions and use a later value to determine the input of a callback supplying the missing result. Both passes have a 65,536-step budget per call. Neither checks candidate overloads against speculative argument types.

For [type defaults](../rfcs/0139-type-parameter-defaults.md), `syntax::TypeParameters` stores all parameter names and the trailing default types on an alias, struct or enum. The [dependency graph](../src/resolve/order.rs) records separate nodes for alias bodies and each optional argument. A use of `Pair<A>` with an omitted second argument depends on that default. A use of `Pair<A, B>` bypasses it. Each default links to the next one in its declaration, so one edge from an application covers its omitted suffix.

The [template resolver](../src/resolve/templates.rs) indexes the local parameter names once and resolves defaults in dependency order. At an application, substitution proceeds from left to right under the usual type size limits. A shortened expression path keeps each supplied position as a parameter of the shortened template. For `Pair<K, V = K>`, this gives `Pair::<_>` a template with the same parameter in both fields. Inference and associated functions handle this like an alias. The public `Environment::type_arity` still gives the full parameter count.

For [type argument placeholders](../rfcs/0137-type-argument-placeholders.md), the [call targets](../src/check/calls/targets.rs) keep explicit choices in the initial substitution and track the source spans of the remaining positions. Arguments on an associated function follow the owner's parameters after expanding any alias. A fixed type filters the compatible members of a result union before the checker tests for a unique match. For a partially known tuple or record, the preview fills open fields and restores fixed types before checking the expression. The [collection constructors](../src/check/calls/constructors.rs) can also use just one dictionary column. Placeholders disappear during checking.

For multiple candidates, [shared parameter types](../rfcs/0102-shared-parameter-types.md) come from the same layouts. The checker compares one written position at a time after applying fixed type arguments. A [read-only preview](../src/check/related/arguments.rs) looks for a missing type or an incompatible literal default. It checks the first reachable result and considers ordinary inference among related values before applying a hint. That keeps independently typed arithmetic and callback bodies intact. The preview shares a 65,536-step limit across the call. Overload selection still sees the actual argument types before the checker widens a value to a union.

[Receiver lookup](../src/check/calls/uniform.rs) can recognize a struct or enum while some fields still need context. In that case the checker selects the owner's method group first and checks the receiver with its signature. An expression whose owner remains uncertain takes the ordinary path, which checks the receiver once and reuses its value. The preview keeps an unexamined type distinct from a missing literal type. A projected tuple field can therefore supply useful context while a neighboring overloaded call waits for checking.

Lowering visits the arguments once in source order. Only the final list of registers is rearranged, so a guard can narrow a later argument and tail calls still have their ordinary positional layout.

The [parameter resolver](../src/resolve/parameters.rs) collects the input position of each binding and checks uniqueness across the function or lambda. Only an outer name can supply an argument label. The [call checker](../src/check/calls/direct.rs) tracks missing positions independently of labels, so an unlabeled tuple or a repeated discard still occupies a slot. The [body checker](../src/check/mod.rs) reserves every incoming register before the [pattern checker](../src/check/patterns.rs) projects fields into locals. A default that reads several fields of the same parameter receives that input only once.

The checker reserves a [private function per default](../src/check/generated/defaults.rs) before checking any expressions. A [scan of each initializer](../src/check/generated/references.rs) limits the inputs to earlier parameters mentioned by name. The number of argument slots passed to a chain of initializers grows with the number of references. Simple integer and boolean literals, unit values and references to earlier inputs can be supplied directly. The linker drops any unused functions.

For [search patterns](../rfcs/0053-search-patterns.md), the [checker](../src/check/text.rs) records the pattern type and tuple width on the [text instruction](../runtime/src/scalar.rs). A tuple containing views travels with a constant byte per field marking the views. Its original fields stay intact. The compiler evaluates the bounds even for an empty tuple. CPython passes the original candidates to native methods and converts a view receiver to `bytes` for the call. Wasm checks numeric ranges before treating any interval as empty and computes the interval only once for all candidates.

The [Wasm search implementation](../runtime/src/evaluate/text/search.rs) walks UTF-8 scalar starts from either end to locate signed bounds. For binary data the bounds are byte offsets. A view supplies an owner, offset and length. The runtime checks the offset and length against the owner, scans the appropriate part of its storage and reports matches relative to the view. Prefixes, suffixes, short intervals and patterns that fill the entire interval use direct comparisons in linear memory. Single-byte searches and scalar counts mark up to four matches per word. Longer searches copy the pattern and reuse one block for the selected bytes. The block size is the larger of 64 KiB and twice the pattern length, limited to the interval, plus word padding. Adjacent blocks share enough bytes for a match to span their boundary. A count skips any starts that overlap the previous match.

The [member checker](../src/check/data.rs) shares field selection between inference and lowering. Real and imaginary components of real values reuse the input or a typed zero. [Exact ratios](../rfcs/0061-integer-ratios.md) of integers use an ordinary tuple. For floats the [Wasm runtime](../runtime/src/evaluate/sequence.rs) reduces the binary fraction and registers both signed integers and their parent in a single [allocation batch](../runtime/src/heap.rs). CPython calls its native ratio method.

For [decimal rounding](../rfcs/0074-round.md), the [Rust evaluator](../runtime/src/scalar/rounding.rs) works with the exact numerator and denominator of a binary64 value. It compares twice the remainder with the divisor, uses quotient parity for ties and converts back to a float once. Precision bounds avoid huge decimal powers. [CPython bytecode](../src/python/emit/limits.rs) calls the native built-in and handles coarse integer precision before a power of ten can be allocated.

[Modular powers](../rfcs/0067-modular-powers.md) use the same Rust arithmetic in [constant evaluation](../src/resolve/constants.rs) and [Wasm](../runtime/src/evaluate.rs). For a negative exponent the evaluator first takes the modular inverse. It reads the magnitude of the exponent one bit at a time and reduces after each square and multiplication. Python calls the native three-argument `pow` and checks the magnitude of the result when the modulus has type `int`.

[Paired division](../runtime/src/scalar/numbers.rs) uses one integer division for both fields. For floating-point inputs, `divmod`, `floor_div` and `%` share the remainder and quotient adjustments. Wasm registers two untraced values and a traced tuple together. Python bytecode calls the native `divmod` and [checks each integer field](../src/python/emit/limits.rs) that could exceed the scalar limit.

The [hexadecimal float parser](../runtime/src/hex/float.rs) retains up to 64 leading bits and records whether any discarded digit is nonzero. After adjusting for the point and binary exponent it rounds once, using a fixed step for subnormal values. The [Wasm runtime](../runtime/src/evaluate.rs) reads the input directly from linear memory. CPython uses the native `fromhex` and `hex` methods.

The [integer text reader](../runtime/src/scalar/radix.rs) recognizes signs and prefixes across block boundaries, normalizes Unicode decimal digits and discards leading zeros. For bases that are powers of two it packs digits directly into the integer. Other bases use groups of up to 1,024 digits. Each pass combines pairs of groups using one common power of the base. Both the reader and [character tests](../runtime/src/evaluate/text/input.rs) consume complete UTF-8 scalars in each Wasm block. Integer formatting checks the bit count, prefix and sign against the string size limit before calling the formatter.

The [integer converter](../runtime/src/scalar/integer_bytes.rs) checks a value against the requested width and pads with the appropriate sign byte. Wasm reads the selected region of a host buffer and verifies redundant high bytes before constructing a bounded integer. The [Python emitter](../src/python/emit.rs) supplies the sign flag as a keyword and checks a zero width explicitly. All targets count the bits of the absolute value.

The [hexadecimal converter](../runtime/src/hex.rs) serves constant evaluation and Wasm. Each 8 KiB input block continues the previous group or digit pair, so a view can refer to part of a large host allocation. The [CPython emitter](../src/python/emit/hex.rs) bounds formatted lengths before native calls. For source inputs over 32 MiB it counts ASCII whitespace to check the decoded length. It copies view contents in logical order for decoding and converts binary input to ASCII text on CPython 3.12 and 3.13.

For [field formats](../rfcs/0077-field-formats.md), the [lexer](../src/lexer.rs) retains literal whitespace, fill characters and leading zeroes. The [parser and type rules](../runtime/src/scalar/format/spec.rs) resolve the options before code generation. The [shared formatter](../runtime/src/scalar/format.rs) handles constants and dynamic Wasm fields. A [bounded input scan](../runtime/src/evaluate/text/input.rs) reads only the necessary UTF-8 blocks for a text precision. The [CPython emitter](../src/python/emit/limits.rs) checks digit counts and large padding requests before calling the native format method. Every part still passes through the interpolation byte budget.

For a [format call](../rfcs/0115-format-calls.md), ordinary lookup selects the built-in before the [checker](../src/check/calls/builtins.rs) looks for a literal or named specification. The constant evaluator and checker [parse a named specification](../src/resolve/constants.rs) once per declaration. Each use resolves its own presentation and alignment from the value type. A named constant can be declared later in a different file. A nonempty specification becomes one `Format` instruction with a value register and checked options. An empty or omitted specification uses display conversion. Both cases avoid the list and join used for interpolation.

For an [expression label](../rfcs/0109-interpolation-labels.md), the [parser](../src/parser.rs) reads the original source from just after the opening brace up to the conversion, format or closing brace. It emits that slice as a literal part before the expression. Comments, escapes and spacing survive parsing. Constants and dynamic code reuse the ordinary interpolation checks and evaluate the expression once.

[ASCII display](../rfcs/0108-ascii-display.md) uses the ordinary [representation](../src/check/display.rs) for the whole value. Constants and Wasm [measure the escaped length](../runtime/src/scalar/convert.rs) before writing the string. The [CPython emitter](../src/python/emit.rs) encodes the representation as ASCII with `backslashreplace`, checks the byte count and decodes the bytes. Both paths finish the conversion before applying field precision or width.

The [real number formatter](../runtime/src/scalar/format/real.rs) rounds a binary64 magnitude directly to decimal digits. General format moves the point in that rounded coefficient when fixed notation applies. Even the smallest subnormal needs at most 1,074 fractional places. The formatter counts any further zeroes before allocating space for them. Native bytecode caps precision for general formats that discard trailing zeroes. For large results that retain them, it measures the exact digits first and reserves room for the extra zeroes.

A [complex field](../rfcs/0079-complex-formats.md) uses the same digit generation twice when both components are visible. A preview with precision 1,075 has at least that many characters per visible finite component. All other characters combined, including the grouped whole parts, occupy fewer than 1,075 positions. Dividing the preview length by 1,075 therefore gives the number of components that need additional zeroes.

The [padding routine](../runtime/src/scalar/padding.rs) measures alignment in Unicode scalars or octets. It checks capacity in bytes before building the result. The compiler uses it for constants and Wasm uses it for calls. [CPython](../src/python/emit/limits.rs) checks the size of the input plus the encoded fill repeated for the missing width, then calls the native method.

[Tab expansion](../runtime/src/scalar/tabs.rs) counts columns since the previous tab, carriage return or newline. One pass checks the exact encoded length, and a second writes the result. For [CPython](../src/python/emit/tabs.rs), a single helper per input family first checks a bound from the number of tabs. It scans the positions only when necessary. Wasm reads [long inputs](../runtime/src/evaluate/text/input.rs) in blocks when removing tabs.

The [runtime build script](../runtime/build.rs) generates Unicode 16.0 [case mappings](../runtime/src/casing.rs) and disjoint ranges for significant cased and case-ignorable characters. The [bytecode emitter](../src/python/emit/casing.rs) links just the tables used by a program on CPython 3.12 and 3.13. Default case folding uses the common and full entries from the [pinned Unicode data](../runtime/data/README.md). CPython 3.14 uses its native Unicode 16.0 methods.

On earlier interpreters, standard library `re` substitutions handle final sigma and the starts of titlecased runs. Grouping substitutions into blocks bounds the number of temporary strings held at once. Each block takes up to 4,096 scalars and extends through the current run. For a title the run continues through all cased scalars. For sigma it also includes case-ignorable scalars. The next block therefore starts with an element that resets the relevant context. All patterns are compiler-generated.

[Character tests](../runtime/src/character.rs) combine letter and printable categories with [Unicode numeric properties](../runtime/data/README.md). One 32-bit word records ten flags and the first code point where they apply. Two flags distinguish the start and continuation of an identifier. [Wasm](../runtime/src/evaluate/text/input.rs) checks up to 8 KiB at a time, ending each block on a scalar boundary. The first character of the second block still uses the continuation rule. A binary view uses the same checked owner, length and offset as a search. [CPython](../src/python/emit/character.rs) uses native methods for text with matching Unicode data, byte strings and byte arrays. On older interpreters the emitter links the Unicode classes a program needs and compiles them once. A contiguous binary view uses a compiled ASCII byte pattern on every version. The patterns contain only compiler-generated classes. Identifier checks match a start character and a possessive repetition of continuation characters against the entire string.

The [local dependency loader](../src/package/graph.rs) visits directory paths breadth first in sorted dependency-key order. Canonical directories determine identity. The shortest logical path breaks ties by key, so directory locations stay out of the binaries. Cycle detection uses an explicit stack. The [import binder](../src/package/imports.rs) indexes module paths before parsing each file. If `model.goo` and `model/Cell.goo` coexist, it scans the type headers of `model.goo` before parsing any calls and reuses those tokens to parse the file. A declaration of `Cell` can then protect `model::Cell::new()` from being redirected to a sibling file. It collects declarations before binding the imports of each individual file. Type lookup, constants, calls and patterns use the declarations and imports visible at the reference. A qualified path consults the destination file’s declarations directly. The package index also gives duplicate names distinct identities and keeps a unique public host name stable when another module adds a private helper. The [module tests](../tests/cli/modules.rs) cover collisions, callbacks and host exports.

[Public re-exports](../rfcs/0103-named-reexports.md) use `syntax::Import.public`. The [binder](../src/package/imports/reexports.rs) visits dependencies before their callers and follows each local chain iteratively. It records the local binding span, the defining package and a shared key for the original declaration. Short dependency imports count distinct public targets. A re-export creates no new item, so host names and tests still come only from the original declarations. The original package also controls access to methods and permission to add an `impl`.

When a parent file contains `pub use`, a deeper file may share its path with a forwarded enum. Keep the last path segment available for variant patterns during parsing. Once the binder knows which names are types, the [package reader](../src/package.rs) repeats parsing only if a provisional type path actually denotes a file. The declaration headers and import bindings are unchanged.

The [import parser](../src/parser/imports.rs) records whether each imported name selects a declaration or a file. It tracks opening braces so that a later import can guide parsing of an earlier path in the same block. The [syntax tree](../src/syntax.rs) keeps file imports in `Module.imports` and the declarations for each local scope in `Module.block_imports`. The resolver binds outer blocks before their children. For each imported name it records the new binding at the opening brace and restores the previous binding after the closing brace. Finding the last change at or before a reference takes a single ordered lookup for that name. The lookup uses the original file and byte offset even in a generated closure or default initializer. [Block imports](../rfcs/0086-block-imports.md) add no instructions or captures.

Since [RFC 0089](../rfcs/0089-module-aliases.md), `syntax::Import.name` has type `Option<Ident>`. A declaration import has a member name. A file alias has `None`, the file path in `dependency` and its qualifier in `local`. For `use mod shop::model as stock;` the binder records the selected file index. A reference to `stock::Row::new` looks up `Row` in that file, checks package visibility, then looks for the associated function. A bare or dot call never searches a file through its alias. The [artifact tests](../tests/order.rs) compare the resulting program and test code against direct paths.

[Import hints](../src/package/imports/hints.rs) run after lookup fails. For a missing lexical name the checker considers declarations in the package and public declarations in direct dependencies. It filters by the use of the name and counts a declaration reached through multiple paths or dependency keys once. A dependency path in an expression can look like a type and its associated function. The checker looks for a matching type member before trying the whole path as a file declaration. It reuses a visible file alias or suggests a qualifier that avoids existing declarations, imports and module paths. Qualified calls thus keep their explicit target through the edit.

The [dictionary constructor](../src/check/collections/from_keys.rs) uses the same owner arguments and value inference as record and enum constructors. A key source supplies one scalar per iteration. Its initializer is evaluated once outside the generated loop. Every row pairs its key with that register, then the ordinary dictionary builder checks keys and keeps the first insertion order. The [result preview](../src/check/related.rs) keeps an unknown overload result distinct from an empty literal, so a method on the stored value keeps priority after indexing.

The [dictionary projection checker](../src/check/calls/projections.rs) runs after lexical lookup. It checks for a receiver method or callable field before asking the [preview](../src/check/related/collections.rs) to fill missing dictionary types from a single matching result. A key hint can pass through a block or loop even when an overloaded initializer hides the value type. Indexing an incomplete list call or slice can supply its element type. The checker still verifies the original receiver, index and result.

The [lookup checker](../src/check/calls/get.rs) uses the key and value types independently. An index can supply the key type of an empty dictionary. A saved argument keeps the key's instructions after the receiver and before any fallback. A result type reaches the value position of a dictionary literal, the second field of a literal pair in `dict(pairs)`, or the shared initializer in `dict::fromkeys`. A block or branch can pass both types to an empty result and just the value type to a literal with known keys. This preserves the widths of arithmetic expressions in keys. Under [RFC 0107](../rfcs/0107-dictionary-lookups.md), a stored value or an unresolved call keeps its own type. For `Option<V>`, the checker builds the complete payload, including a union tag when `V` is a union.

The [traversal code](../src/check/traversal.rs) keeps a dictionary's entry register and selects a field when a consumer reads a row. Adjacent columns of the same dictionary can share an entry register and length. Wasm already stores an ordered list of pairs. CPython takes an ordered snapshot for indexed access. Saving a column materializes the ordinary list. The [linker](../src/link/rows.rs) replaces an entry snapshot followed immediately by its sole length read with the dictionary's own length.

[Membership](../src/check/calls/values.rs) and list searches share the element hint and the first equal position. A computed probe can supply missing component types. Its instructions run before the source for `in` and after it for `contains`. A miss gives `false` in a membership test and fails a required `index` lookup.

The [operand checker](../src/check/operands.rs) lets a required result type guide a dictionary merge or set operation. Otherwise it checks the operand with stronger evidence first and keeps the instructions in source order. A set can take its element type from a peer while retaining its own kind. [Dictionary evidence](../src/check/related.rs) can combine a key from one side and a value from the other. Only the ordinary checker can accept a value at that type. The receiver preview can keep an outer collection visible even if a projected element needs overload resolution. [Compound assignments](../src/check/assignment.rs) reuse the old value's type whether the destination is a local or an indexed entry.

[Set predicates](../src/check/calls/set_relations.rs) use ordinary set comparisons where possible. A dictionary and a compact range already support lookup. These sources have distinct keys, so a length comparison can rule out containment. For disjointness, the generated code visits the shorter side. Repeated elements in a list can make its length misleading. A subset test indexes its keys once. Superset and disjointness checks on a sequence walk it in order and stop at the first counterexample.

The [ordering checker](../src/check/calls/ordering.rs) evaluates sorting keys once in input order. The [Wasm implementation](../runtime/src/evaluate/table.rs) stably sorts integer row positions. For larger scalar keys it groups equal values, caches repeated addresses and fills each group in input order. The [Python emitter](../src/python/emit.rs) can sort items directly or sort indices by saved keys. For calls with keyword arguments it uses [`KW_NAMES` in CPython 3.12](https://docs.python.org/3.12/library/dis.html#opcode-KW_NAMES) and `CALL_KW` in [3.13](https://docs.python.org/3.13/library/dis.html#opcode-CALL_KW) and [3.14](https://docs.python.org/3.14/library/dis.html#opcode-CALL_KW).

The [row optimization](../src/link/rows.rs) runs after reachability and before tail rewriting and slot reuse. When a caller builds a tuple immediately before invoking a private callback, it can pass the component registers in place of the tuple. The linker checks for one reference to the function, one invocation of the closure and one use of the tuple. The callback may read individual fields, including several reads of the same field. Each projected register must have one definition. Keeping the whole tuple, as a filter does for matching rows, preserves its original representation.

This transformation leaves the environment in slot zero, shifts later parameters and temporaries, and redirects reads of each projected value to the matching parameter. Adjacency ensures that another expression cannot change a component before the call. Even an ignored component is evaluated. The linker widens a call to at most 16 parameters and removes up to eight adjacent packs. All other calls keep their existing signatures. Both targets consume the same linked representation.

For a [user-defined loop source](../rfcs/0131-loop-sources.md), the [iteration checker](../src/check/calls/iteration.rs) keeps the original value in its register and resolves a single `iter` call before entering the loop. The [preview](../src/check/related/loops.rs) consults the same targets for comprehension bindings. The [default expression visitor](../src/check/generated/references.rs) includes an earlier parameter named `iter` when a loop might call it. The returned sequence enters the ordinary traversal code on both targets.

The [loop checker](../src/check/loops.rs) resolves each label to its nearest visible loop. For a nonlocal branch, `BreakTo(n)` and `ContinueTo(n)` skip `n` inner loops. [Wasm](../src/wasm/code.rs) calculates the branch distance from the current nesting and the target header, including conditional blocks. [CPython](../src/python/emit.rs) keeps the header and exit of each open loop for jump assembly.

The [traversal code](../src/check/traversal.rs) builds a loop over a single logical index. Each string input advances a separate offset in its native storage units. Direct uses of `enumerate`, `zip` and `reversed` combine input lengths and read one row per iteration. A reversal reflects the row index around the last complete row. A string cursor starts at the matching boundary between scalars, then steps forward or backward in UTF-8 on Wasm and in scalar positions on Python. When a loop immediately destructures a row, the pattern checker reads the matching component registers directly. A name that retains an entire tuple or subtuple still gets a packed value. A saved result collects the rows into a normal list.

A sequence consumer may know the type of each item before it sees the input. The [type preview](../src/check/related/receivers.rs) lets a tuple, range or other iterable retain its own type through a generic wrapper. If multiple call signatures accept the arguments' labels and count, the [call checker](../src/check/calls/direct.rs) resolves the arguments without a result hint. The preview records that fact without selecting an overload. It retains list context for an empty list or a branch that may need the expected type.

For [tuple traversal](../rfcs/0114-tuple-sequences.md), the [checker](../src/check/data.rs) evaluates the receiver once and emits its static field count for `len`. A dynamic read requires a common element type. `TupleIndex(tuple, position, width)` keeps both input registers live through the read. Wasm checks the unsigned position against the field count before computing the address. CPython checks the sign and uses a native subscript. An immediate consumer can read a tuple slice directly. Saving the slice collects a list.

The [tuple checker](../src/check/tuple_ops.rs) treats a [sum of tuple literals](../rfcs/0117-tuple-concatenation.md) as one sequence of fields for contextual typing and emits one `Pack`. For other tuples it checks the operand widths, divides a unique matching result type at the boundary and applies the expanded type limit. `Op::TupleConcat { left, right, left_width, right_width }` carries two registers and two field counts. Wasm retains the source blocks across allocation and uses two `memory.copy` instructions. CPython emits native tuple addition. Rust tools that match the public IR exhaustively need to handle the new operation.

For [tuple repetition](../rfcs/0120-tuple-repetition.md) the count comes from a literal or a constant visible at the multiplication. A selector on a fresh product can supply a type to the source field at the selected position modulo the source width. A full result type must agree across all copies to supply a source type. The [size check](../src/types.rs) counts the root once and each field subtree once per copy before expanding the type. `Op::TupleRepeat { source, width, count }` keeps the count in the instruction. CPython multiplies a native tuple. Wasm copies the initialized prefix into a single traced block, doubling it until the last partial or complete copy. A count of one needs no instruction.

[Queries](../src/check/calls/queries.rs) consume a direct traversal without saving all its rows. Length reads the computed row count. The index check runs before translating any position. [`get`](../src/check/calls/get.rs) builds an optional result when the caller omits a fallback. With an explicit fallback it evaluates each argument once in order, checks the position or key and copies the selected value directly. Only a hit reads the row. Folds and predicates use the same traversal as a loop. A filter grows its own list when an item passes.

[Reduction from the first item](../rfcs/0122-reduce.md) checks both parameters and the result against the same item type. The [callback preview](../src/check/related/callbacks.rs) can use an annotation on either parameter, including when a later reduction supplies context to an earlier value. The loop starts with a cleared accumulator root and a separate flag. The first row initializes the accumulator. Each later row invokes the callback with the accumulator and that row. One final branch produces the nullable accumulator. A final `None` and an empty reduction both yield the singleton.

[Running accumulators](../rfcs/0123-scan.md) share the `fold` loop. For `scan` the checker takes the expected accumulator type from the output element type when the callback has no annotation. It checks the original row count against the list limit before adding one, allocates a single result list and pushes the seed. Each invocation updates the accumulator register and pushes its new value into the list. A fold emits only the accumulator update.

[Search](../src/check/calls/search.rs) uses the same traversal loop. The loop advances its index before a callback can continue, so `position` subtracts one from the next index on a match. `find_map` returns the selected option directly. `filter_map` reads a payload only in the present branch and grows the list as needed. The [callback type preview](../src/check/related/callbacks.rs) uses the shared inference budget.

[Value search](../src/check/calls/values.rs) visits only the requested row interval. A search value can fill missing element types, including inside `zip`. When an overload must be selected first, the checker holds its instructions until the receiver has run. The [type preview](../src/check/related/loops.rs) tracks the names introduced by a comprehension's generators and guards. Ordinary rows use the language's equality operations. A required position passes through `RequirePosition`, which raises `ValueError` for a miss on all three targets.

A compact range has at most one matching row. `RangePosition` yields the original position or `-1`. The [Wasm runtime](../runtime/src/evaluate/sequence.rs) uses an `i64` difference. The [Python emitter](../src/python/emit.rs) tests integer membership before calling the range's `index` method. For another numeric type the checker projects a possible `i32` only after a bounds check, then verifies equality with the original value. The generated code subtracts the window offset and checks alignment with the stride. For a reversed traversal it reflects the search bounds before testing the position. This keeps the arithmetic within `i32` even when the candidate is outside the window.

[Fallible iteration](../src/check/calls/fallible.rs) keeps the current wrapped accumulator for `try_fold`. The other operations grow a private list as successes arrive. A failure jumps out of the loop with its original payload. The success list is wrapped once when the traversal finishes. The [callback preview](../src/check/related/callbacks.rs) supplies element and accumulator context without calling the step function.

The [nullable layout helpers](../src/check/nullable.rs) use the tag order of `T | None`. Adding `None` to a union preserves its other tags. A generic function that needs this information receives a hidden integer describing the actual argument. Zero denotes the singleton, negative values select a plain or opaque Python payload, and positive values count the present union members. The [requirements pass](../src/check/requirements.rs) forwards that information through calls and captures.

The [return checker](../src/check/returns.rs) passes a `Result` context down value-producing paths of blocks, branches, matches and loop exits. It wraps a plain success once. Widening a result converts the active field and preserves its outer tag. Postfix `!` branches to the nearest status hook or returns the failure to the caller. HIR preserves the checked type. The shared IR describes the ordinary tagged value.

The [MIR pass](../src/mir/results.rs) identifies known `Result` variants,
guarded payloads and unchanged errors. `MakeResult` carries a known
variant and payload into the backend IR. `ResultTag` keeps checked
discriminators distinct from ordinary field reads.

The [linker](../src/link/results.rs) follows calls, copies, joins and
returns before reusing local slots. It records `result_slots` for
locals whose tag and payload can stay separate. A whole-value load in
the [CPython emitter](../src/python/emit/failures.rs) constructs the
pair. A field read needs only its local. When the
[local allocator](../src/link/locals.rs) proves that a payload read
is the last use of a result, `TakePayload` also drops the reference
from that slot. This lets a tensor be collected after destructuring,
even if no other result reuses the slot. Indirect calls with an
erased result keep a value adapter.

The [forwarding pass](../src/python/emit/failures/forwarding.rs)
recognizes direct propagation and success maps whose error paths
forward the original failure. A private exception carries that
failure across calls. The delayed case shares intervening work between
the success and failure paths, then reraises the pending exception.
An unrelated Python exception unwinds immediately. Protected scopes
keep their own exit order. Python exports and callbacks translate the
error only at the boundary. See [RFC 0302](../rfcs/0302-python-result-propagation.md).

The [transparent enum layout](../src/resolve/transparent.rs) associates each variant with its positions in a canonical union. [Projections](../src/check/transparent.rs) can use the original register for a single variant or narrow a subset of union members after testing their tags. HIR keeps the nominal type. The host signature describes the payload representation. A nested Python conversion checks the object's type once and builds the tags along its path.

For an omitted result with local propagation, [signature inference](../src/check/returns/inference.rs) collects the successful returns and the errors in a preliminary check. A selected callee with a pending result is checked first. An explicit annotation breaks a dependency cycle. Lambdas collect their own returns. The complete check then uses the resolved signatures for diagnostics, HIR and emitted code.

[Option and Result operations](../src/check/calls/outcomes.rs) use the same tags as `!`. The checker evaluates arguments before the branch, emits payload reads inside the active branch and calls a lazy fallback only on failure. Converting a present item to `Result` constructs a tagged success. [Type inference](../src/check/related/outcomes.rs) can use a fallback's type to fill the success type of a missing constructor. In a chain, `and_then` preserves the error type and `or_else` preserves the success type. That known component can supply context for a partially typed constructor in the callback.

For [inclusive slices](../rfcs/0110-inclusive-slices.md), [the checker](../src/check/sequences.rs) checks that the last index is at least the start and strictly below the length. Only then does it add one to obtain the exclusive end. This keeps the addition within `i32`. Reads, writes and direct traversals share the same conversion. The [syntax tree](../src/syntax.rs) uses `SliceBounds` for both reads and assignments. Its `end` distinguishes included, excluded and omitted bounds.

[Predicate windows](../src/check/calls/windows.rs) start with the boundary at the end of the input. On the first false answer, the loop records the current index and stops. The [traversal](../src/check/traversal.rs) has already advanced the counter, so the current index is one less than the next position. The test and the consumer use independent text cursors. The selected interval uses the same projections as `take` and `drop`, without a temporary list of items or test results.

[Sequence windows](../src/check/traversal/windows.rs) translate a slice of a reversed traversal back into the original row order. Each new slice adjusts the starting offset and length. Text cursors retain the scalar count of the complete string, so reversing a prefix starts at that prefix's end. Contiguous range windows use a smaller progression. Its last boundary uses the existing stop value to avoid computing an out-of-range step.

For [adjacent pairs](../rfcs/0126-pairwise.md), the [window code](../src/check/traversal/windows.rs) combines two positions of the same evaluated input. The second position starts one row later on nonempty input. Each side of the zip uses its own text cursor. A compact range keeps its original bounds on both sides. A direct length query reads no elements, and a destructuring loop can use both fields without allocating a tuple.

For [`unzip`](../rfcs/0128-unzip.md), each item type in the expected tuple of lists can supply a field type for the input row. The [column code](../src/check/calls/columns.rs) checks the combined output size before creating any column lists. One loop appends all fields. A saved tuple needs field reads. A direct producer such as `zip` exposes the fields already, so only the result tuple and any nested tuples kept as elements need packing.

For [`flatten`](../rfcs/0129-flatten.md), homogeneous tuple rows give the final list size before the loop. A direct producer can push each field straight into the list. When group lengths can differ, the same code grows one private list and tests each length against the remaining space before visiting that group's items.

For [tuple truth](../rfcs/0127-tuple-truth.md), the checker evaluates the argument before producing a boolean. A direct `bool` call can read the length of an uncollected traversal. For tuple rows, the [query checker](../src/check/calls/queries.rs) can answer predicate-free `any` from the length and `all` with a constant. It still builds the traversal plan first, so a bound check or an exit in an argument takes effect. Explicit predicates use the regular loop.

A `step_by` traversal maps a row position `i` to `offset + stride * i` after any reversal. When sampling from the end, the remainder of `(length - 1) % step` gives the lowest selected position in the previous traversal. The checker multiplies successive strides only when two or more rows remain. In that case the difference between two selected positions fits `i32`. [Sampled text cursors](../src/check/traversal/cursors.rs) track the previous scalar index and native offset. Wasm moves by the signed difference between successive reads and allocates only the requested characters. CPython can use the scalar index directly.

[Iterable joins](../src/check/text/join.rs) save the separator and input once. The checker resolves each part in a direct binary list before assigning union tags. A first buffer can give a later generic call its missing type. An overload can still supply a different concrete buffer type. For a direct traversal, a first pass subtracts the visible lengths and gaps from the byte limit. A second pass reads the saved rows into private storage. It never calls the source expression again. Homogeneous lists of strings or buffers keep the native join operation.

`Op::JoinScalars` inserts separators between UTF-8 scalars on Wasm and calls `str.join` on CPython. Before multiplying by the gap count, the checker compares the separator width with the remaining space divided by that count. `Inst::PushBuffer` appends one measured string, buffer or view. A Wasm view uses its backing buffer and absolute byte offset. `Op::FinishText` makes the finished UTF-8 storage a string on Wasm and decodes the private byte array on CPython. Rust users matching [IR variants](../src/ir.rs) exhaustively need to handle these additions.

[Range reductions](../src/check/calls/ranges.rs) check zero membership for `any` and `all` without predicates. On a sampled range, the checker also tests whether the original position of zero lies inside the window and aligns with the stride. An exact sum uses the two selected endpoints, so even a difference outside `i32` is representable. For a length `n`, an `i32` sum divides the even factor in `n * (n - 1) / 2` before multiplying with wrapping arithmetic. An `int` sum uses a shared private helper. It checks the total at a sign change as well as at the end to preserve the scalar size limit. Sums involving floating-point numbers keep the original order of addition.

The [context selector](../src/check/context.rs) searches for a single compatible union member. With no expected type, the [related literal checker](../src/check/related.rs) can combine partial type information from neighboring expressions. This read-only pass cannot allocate compiler registers or create closures. Only a complete, validated type can enter ordinary checking.

The [pattern checker](../src/check/patterns.rs) records tests and bindings as paths through fields. It tests the tag before reading a payload unless the type or the coverage proof guarantees that the field is present. Conditional bindings defer new locals until the test succeeds. For `let ... else` the [control flow checker](../src/check/control.rs) requires every path through the failure block to exit. The [coverage analysis](../src/check/patterns/coverage.rs) specializes earlier unguarded arms one field at a time. A row with no tests left covers every remaining possibility. If no row remains, the choices leading to that point describe a missing case. Untested recursive fields stay opaque.

For [exhaustive bindings](../rfcs/0138-exhaustive-bindings.md), the [resolver](../src/resolve.rs) collects enum declarations before checking parameter patterns. The first alternative supplies names for later defaults. The pattern checker validates all branches and applies the same coverage limits as for a single unguarded arm. When the alternatives bind the same names along identical field paths, [projection](../src/check/patterns/alternatives.rs) can skip the tests. Nested choices retain their tests because the result can change which field a surrounding alternative selects.

Each [match arm](../src/syntax.rs) has a slice of guard conditions. An empty slice contributes the pattern to coverage. The [checker](../src/check/patterns.rs) tests the arm pattern before evaluating any guard and checks a single copy of the arm body. [Type inference](../src/check/related/scopes.rs) tracks both the types and mutability of pattern bindings, so it can use the result of a successful type test on an immutable local inside a nested match.

The [parser](../src/parser.rs) stores a chain of tests as a slice in `ExprKind::If` and `StmtKind::While`. For an [if chain](../rfcs/0070-condition-chains.md), the checker guards each later test with a shared boolean. Each step first projects the preceding successful bindings. The final branch projects the last bindings and has one alternative in the outer scope. A loop emits a break on failure and a comprehension emits a continue. The [type preview](../src/check/related/scopes.rs) follows these scopes when inferring a branch or loop result.

The [integer pattern checker](../src/check/patterns/integers.rs) converts integer endpoints to half-open intervals. It handles the signed limits separately and uses exact arithmetic for `int`. The generated comparisons need no iteration. For an integer subject, [coverage](../src/check/patterns/coverage/integers.rs) merges adjacent and overlapping intervals in an ordered map. Guarded alternatives track their own intervals until the guard. For nested fields the checker splits each candidate at the relevant endpoints and explores one interval at a time, preserving tests on the remaining fields.

For a [tuple rest](../rfcs/0121-tuple-rest-patterns.md) the [pattern checker](../src/check/patterns.rs) knows every field position. It resolves suffix indexes at compile time and leaves skipped fields out of the coverage tests. A name for the whole tuple reuses the subject, and a rest of width zero yields unit. A partial binding uses `Op::TupleFields { source, start, width }` for a native tuple slice on CPython or a single contiguous copy on Wasm. The [projection code](../src/check/patterns/projections.rs) can pack a selection from a direct `zip` row without building the complete row first.

[List patterns](../src/check/patterns/lists.rs) start with an exact or minimum length test. The [coverage checker for lists](../src/check/patterns/coverage/lengths.rs) considers representative lengths in increasing order. At each length it translates suffix tests to absolute positions, so a prefix and a suffix can refer to the same element across arms. Once all exact lengths have passed and the longest prefix and suffix are disjoint, every longer list has the same coverage. Each branch shares unchanged tests with its siblings.

The [projection code](../src/check/patterns/projections.rs) uses a traversal's computed length to match it directly. After the length test succeeds, matching reads just the rows used by tests or bindings. A named rest collects the specified interval with a cursor per string. Row indices stay relative to the original traversal, so enumeration keeps its original positions even inside a reversed slice.

For a [whole-value binding](../rfcs/0072-at-bindings.md), the [pattern checker](../src/check/patterns.rs) records a local at the current path, then checks the nested pattern at that same path. Only the nested pattern contributes tests. A whole list binding on a direct traversal collects the same rows as `[..all]` after the tests succeed. Each synthetic [traversal row](../src/check/traversal.rs) remembers the register for its tuple so that keeping an outer tuple and an inner pair packs each one once.

[Alternatives](../src/check/patterns/alternatives.rs) check each branch against the first branch's bindings. They copy selected values into shared registers by name. Only coverage analysis expands independent choices into combinations. It counts those combinations before allocating them and tracks which source branches contribute at least one reachable case. For a guarded arm it removes the temporary coverage before checking the next arm.

Register 0 stores the closure environment. Arguments start at 1, followed by temporaries. An instruction consumes registers whose values were already evaluated. A read of a mutable binding takes a snapshot before any later operand executes. This keeps source evaluation order independent of each target's stack convention.

## Using the Rust library

```rs
use goolang::{Package, python, wasm};

fn build(path: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
  let package = Package::load(path)?;
  let program = package.check().map_err(|err| package.render(&err))?;
  let module = wasm::emit(&program)?;
  let bytecode = python::emit_for(&program, python::Version::Py313)?;
  Ok((module, bytecode))
}
```

Use `Package::single` for in-memory source. `Package::load` reads local dependencies. `Package::sources` lists root members and `Package::dependency_count()` counts unique direct and transitive dependencies. `Package::test_suite` takes a name substring and returns a separately linked program with the selected tests. Public compiler types and the JSON representation are experimental.

The first field of `Ty::Struct` and `Ty::Enum` is a `types::TypeName`. Clone the resolved name to retain declaration identity. Use `name.as_str()` for a lookup in `Environment::structs` or `Environment::enums`. Its JSON representation remains the lookup string.

## What the checks cover

| Suite | Evidence |
| --- | --- |
| [Scalar semantics](../runtime/src/scalar/tests.rs) | Numeric comparisons, checked conversions, display, and operation signatures |
| [Union tags](../tests/fixtures/union_tags/src/api.goo) | [Name collisions and aliases](../tests/order.rs), [shared dependencies](../tests/cli/dependencies.rs), widening and host payloads on [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) |
| [Default arguments](../tests/defaults.rs) and [execution](../tests/conformance/defaults.rs) | Omitted arguments, order of effects, declaration scope, fresh [host values](../tests/fixtures/defaults.goo) and a 1,050-parameter chain |
| [List operators](../tests/conformance/list_ops.rs) | Mixed-width counts, literal context, size checks and [shared host rows](../tests/fixtures/list_ops.goo) |
| [Shift and power assignments](../tests/conformance/shift_assignments.rs) | Adjacent generic types, evaluation order, [fixed and arbitrary precision](../tests/fixtures/shift_assignments.goo), negative counts and large results |
| [Inclusive slices](../tests/conformance/inclusive_slices.rs) | Equal endpoints, extreme ranges, Unicode positions, replacement order, early exits and exact limits |
| [Slice assignment](../tests/conformance/slice_assignment.rs) | Insertion, deletion, overlapping views, early exits, length limits, [host buffers and closures](../tests/fixtures/slice_assignment.goo) |
| [Indexed updates](../tests/conformance/indexed_updates.rs) | Snapshot semantics, compound read order, missing keys, early exits, [host inputs and retained copies](../tests/fixtures/indexed_updates.goo) |
| [Record updates](../tests/conformance/record_updates.rs) | Source order, [diagnostics and field reads](../tests/record_updates.rs), generic bases, nested updates and [host sharing](../tests/fixtures/record_updates.goo) |
| [Callback context](../tests/conformance/callbacks.rs) | Partial signatures, nested branches, source order and [captured values retained across collection](../tests/fixtures/callbacks.goo) |
| [Literal exits](../tests/conformance/literal_exits.rs) | Item types, key and value order, loop exits and selected results |
| [Literal selections](../tests/conformance/literal_selection.rs) | Nested values, comprehensions, checked lookups, width preservation, [source order](../tests/order.rs) and [captured receivers](../tests/fixtures/literal_selection.goo) |
| [Shared parameter types](../tests/conformance/shared_parameters.rs) | Aligned labels, generic owners, callback captures, [method precedence](../tests/cli/modules.rs), [disagreement](../tests/check.rs) and [stable output](../tests/order.rs) |
| [Named calls](../tests/conformance/named.rs) | Generic callbacks, effects, early exits, overloads, tail calls and retained [host results](../tests/fixtures/named.goo) |
| [Default type parameters](../tests/conformance/type_defaults.rs) | Short applications, [dependency cycles and limits](../tests/aliases.rs), [order](../tests/order.rs) and [saved callbacks](../tests/fixtures/type_defaults.goo) |
| [Type argument placeholders](../tests/conformance/type_holes.rs) | Fixed and inferred positions, aliases, nested literals, overload arity and union selection |
| [Type requirements](../tests/conformance/type_requirements.rs) | Generic collection keys, partial local dictionaries, implicit calls, captures and tail recursion |
| [Type argument checks](../tests/specialization.rs) and [execution](../tests/conformance/specialization.rs) | Erased signatures, caller parameters, overloading, [result context](../tests/conformance/result_context.rs), partial callback context and explicit collection types |
| [Alias analysis](../tests/aliases.rs) and [execution](../tests/conformance/aliases.rs) | Transparent layouts, fixed and repeated arguments, recursive definitions, key checks and type growth |
| [Lambda inputs](../tests/conformance/context_inputs.rs) | Input annotations, callback dependencies, receiver methods and evaluation order |
| [Callback results](../tests/conformance/using_result.rs) | Dependent operations, result constraints, receiver selection and closures |
| [Contextual callbacks](../tests/conformance/using.rs) | Receiver priority, lexical forwarding, generic references, defaults and capture order |
| [Declared lambda results](../tests/conformance/lambda_results.rs) | Generic inputs, early exits, matching function types, nested closures and [captures across collection](../tests/fixtures/lambda_results.goo) |
| [Exhaustive bindings](../tests/conformance/exhaustive_bindings.rs) | Alternatives, shared field paths, [coverage and diagnostics](../tests/patterns.rs) and [captured values](../tests/fixtures/exhaustive_bindings.goo) |
| [Function parameter patterns](../tests/conformance/fn_patterns.rs) | Whole-value labels, defaults, closure captures, [package order](../tests/order.rs) and [host argument positions](../tests/fixtures/fn_patterns.goo) |
| [User-defined loop sources](../tests/conformance/iterable.rs) | Static receivers, lexical callbacks, implicit calls in defaults, [import scope](../tests/cli/modules.rs) and [retained loop variables](../tests/fixtures/iterable.goo) |
| [Loop labels](../tests/conformance/loop_labels.rs) | Shadowing, crossings through guards and comprehensions, 56 nested loops and [binary comparisons](../tests/order.rs) after renaming |
| [Loop expressions](../tests/conformance/loop_expressions.rs) | Break targets, result types, early exits, nested control, default arguments and [captured iteration values](../tests/fixtures/loop_expressions.goo) after collection |
| [Range coverage](../tests/range_patterns.rs) and [execution](../tests/conformance/range_patterns.rs) | 4,603 subsets compared with enumeration, nested coverage limits and [host comparisons](../tests/fixtures/range_patterns.goo) across integer widths |
| [Whole-value bindings](../tests/conformance/at_bindings.rs) | Type annotations, nested projections, traversal order, [tuple packing](../tests/patterns.rs) and [retained closures](../tests/fixtures/at_bindings.goo) |
| [Match guards](../tests/conformance/match_guards.rs) | Captures, shadowing, typed unions, coverage and [short-circuit effects](../tests/fixtures/match_guards.goo) for overlapping alternatives |
| [Condition chains](../tests/conformance/condition_chains.rs) | Effects, captures, loop exits, narrowing, defaults, [branch depth](../tests/patterns.rs) and [host callbacks](../tests/fixtures/condition_chains.goo) |
| [Conditional bindings](../tests/conformance/conditions.rs) | Scoped names, repeated input effects, nested loops, propagation and tail calls |
| [Pattern analysis](../tests/patterns.rs) and [execution](../tests/conformance/patterns.rs) | 512 sets of boolean patterns, missing examples, typed payloads, recursive values and guard effects |
| [List coverage](../tests/list_patterns.rs) and [execution](../tests/conformance/list_patterns.rs) | 3,072 combinations of flat and nested patterns compared with enumerated boolean lists, guards, rests, typed members and work limits |
| [Reduce](../tests/conformance/reduce.rs) | Empty and singleton inputs, left-to-right effects, inferred callbacks, projections and [retained entries](../tests/fixtures/reduce.goo) |
| [Scan](../tests/conformance/scan.rs) | Running values, equivalent prefix folds, capacity checks and [retained histories](../tests/fixtures/scan.goo) |
| [Reductions](../tests/conformance/reductions.rs) | Truth conversions, callback order and all 16 pairings of numeric element and start types on empty and nonempty inputs |
| [Value search](../tests/conformance/value_search.rs) | Whole-item equality, bounds, empty list inference, source order, very large sampled ranges and [host calls](../tests/fixtures/value_search.goo) |
| [Search and projection](../tests/conformance/search.rs) | Effect order, stopped searches, nested empty inputs, mixed-width text, callback captures, [large searches and retained rows](../tests/fixtures/search.goo) |
| [Fallible iteration](../tests/conformance/fallible.rs) | Callback order, discarded prefixes, unchanged errors, type context and retained [host values](../tests/fixtures/fallible.goo) |
| [Option and Result](../tests/conformance/outcomes.rs) | Eager arguments, lazy recovery, 1,001 comparisons with explicit matches and 20,000 retained [host results](../tests/fixtures/outcomes.goo) |
| [Flattening one level](../tests/conformance/flatten.rs) | Group order, typed empty inputs, field agreement, closures and octet snapshots |
| [Collecting tuple columns](../tests/conformance/unzip.rs) | Column types, traversal order, empty inputs, lexical calls and nested rows |
| [Tuple truth](../tests/conformance/tuple_truth.rs) | Row presence, field tests, lexical predicates and evaluation order |
| [Adjacent pairs](../tests/conformance/pairwise.rs) | Overlap, cursor positions, snapshots, compact ranges and callback context |
| [Sampling](../tests/conformance/sampling.rs) | Repeated steps, reversed slices, original positions, side effects, [compact reductions and Unicode closures](../tests/fixtures/sampling.goo) |
| [Predicate windows](../tests/conformance/predicate_windows.rs) | First failure, effects, sampled text, nested projections and [retained entries](../tests/fixtures/predicate_windows.goo) |
| [Sequence windows](../tests/conformance/windows.rs) and [host checks](../tests/python.rs) | Every interval of a mixed-width string, strict bounds, 512 range slices and 1,116 sets of range queries |
| [Selection and sorting](../tests/conformance/ordering.rs) | Earliest tied keys, NaN and signed zero, stable ordering, callback order, compact ranges and 150 generated sequences |
| [Tuple sequences](../tests/conformance/tuple_sequences.rs) | Typed traversal, checked positions, slicing, effects, callbacks, conversions and the [shared host fixture](../tests/fixtures/tuple_sequences.goo) |
| [Tuple addition](../tests/conformance/tuple_add.rs) | Literal and saved joins, mixed fields, overloads, effects and the [shared host fixture](../tests/fixtures/tuple_add.goo) |
| [Tuple repetition](../tests/conformance/tuple_repeat.rs) | Count scope, selection, size limits, single evaluation and [shared references on both targets](../tests/fixtures/tuple_repeat.goo) |
| [Iteration](../tests/conformance/traversal.rs) | Single-pass string cursors, direct and saved zipped rows, large ranges, input order, snapshots and name resolution |
| [Contextual typing](../tests/conformance/inference.rs) | Union member selection, constructor templates, nested collection literals, lambda arity, related data, conditional scopes and effect order |
| [Alternatives](../tests/conformance/alternatives.rs) | First-match selection, shared guards, nested alternatives, binding order, captures and tail calls |
| [Lambda patterns](../tests/conformance/lambda_patterns.rs) and [diagnostics](../tests/lambda_patterns.rs) | Nested records, tuples, arity, captured values, duplicate names and wide callback inputs |
| [Destructuring](../tests/conformance/destructuring.rs) | Nested patterns, generic structs, fresh loop bindings, captures and guarded payloads |
| [Tuple rests](../tests/conformance/tuple_rest.rs) | Fixed middle types, unit, ranges, alternatives, direct rows and [retained references](../tests/fixtures/tuple_rest.goo) |
| [Collection and data display](../tests/conformance/display.rs) | Record fields, variant tags, nested strings, deterministic ordering, exact size limits and 10,000 formatted pairs |
| [Structural equality](../tests/conformance/equality.rs) | Tags, ordered fields, NaN, membership, shared helpers and 50,000-node comparisons |
| [Comprehensions](../tests/conformance/comprehensions.rs) | Clause ordering, type hints, scoped bindings, sparse results, early exits and 62 nested iterations |
| [Checked format calls](../tests/conformance/format_calls.rs) | Default display, named specifications, callbacks, effects and the [host limits for a single value](../tests/fixtures/format_calls.goo) |
| [Field formats](../tests/conformance/field_formats.rs) | Typed presentations, signs, grouped digits, multibyte fills, [saved values and size limits](../tests/fixtures/field_formats.goo) |
| [Real number formats](../tests/conformance/real_formats.rs) | Decimal rounding, exponent selection, signed zero, percentages and [large precision checks](../tests/fixtures/real_formats.goo) |
| [Complex number formats](../tests/conformance/complex_formats.rs) | Component signs, shared width, compact layout and [combined precision limits](../tests/fixtures/complex_formats.goo) |
| [ASCII display](../tests/conformance/ascii_display.rs) | All three escape widths, Unicode names, nested data, receiver priority, precision, side effects and early exits |
| [Expression labels](../tests/conformance/interpolation_labels.rs) | Verbatim source, comments, line endings, nested fields, conversions and output limits |
| [Interpolation](../tests/conformance/interpolation.rs) | Nested expressions, constant folding, quoted output, control flow and 2,048 adjacent fields |
| [Text and binary methods](../tests/conformance/text.rs) | 2,600 paired text and byte results, whitespace, size limits and non-overlapping patterns |
| [Search patterns](../tests/conformance/search_patterns.rs) | All octets, mixed tuple types, early returns and [host-supplied candidates](../tests/fixtures/search_patterns.goo) |
| [Search bounds](../tests/conformance/bounds.rs) | Absolute positions in Unicode text and binary data, every interval in the sample inputs, matches across blocks and a count-sensitive replacement limit |
| [Lines and partitions](../tests/conformance/splitting.rs) | Directional overlap, all line endings, snapshots, typed triples, missing delimiters and exact field limits |
| [Sequence conformance](../tests/conformance/sequences.rs) | Extreme ranges, buffer sharing, UTF-8 slicing, evaluation order and strict bounds |
| [Byte-array context](../tests/conformance/binary_context.rs) | Chained calls, split and partition fields, lexical bindings, [equivalent output](../tests/order.rs) and [host results](../tests/fixtures/binary_context.goo) |
| [Iterable joins](../tests/conformance/join.rs) | Unicode boundaries, direct windows, binary unions, [lexical scope](../tests/cli/modules.rs), resource limits and [retained host results](../tests/fixtures/join.goo) |
| [Checked octets](../tests/conformance/checked_octets.rs) | Integer inputs, direct rows and [views across host calls](../tests/fixtures/checked_octets.goo) |
| [Inserting an item](../tests/conformance/sequence_insert.rs) | Signed positions, traversal order, evaluation order, [saved values and views](../tests/fixtures/insert.goo) |
| [Extending a sequence](../tests/conformance/extend.rs) | Traversal order, size limits, byte checks, snapshots and [host inputs](../tests/fixtures/extend.goo) |
| [Appending a value](../tests/conformance/append_context.rs) | List inference, byte literals, user methods, early exits and [host snapshots](../tests/fixtures/append_context.goo) |
| [Binary operators](../tests/conformance/binary_operators.rs) | Byte array inference, appending sliced views, [host buffers](../tests/fixtures/binary_operators.goo), snapshot lifetime and limits |
| [Set and dictionary operators](../tests/conformance/keyed_operators.rs) | Empty operands, mixed set kinds, result unions, snapshots, [host collections](../tests/fixtures/keyed_operators.goo) and [file order](../tests/order.rs) |
| [Set relationships](../tests/conformance/set_relations.rs) | Scalar key types, short-circuiting, lexical scope and [large compact ranges on both targets](../tests/fixtures/set_relations.goo) |
| [Dictionary lookups](../tests/conformance/dictionary_lookups.rs) | Context for keys, values and callbacks, evaluation order and [retained methods](../tests/fixtures/dictionary_lookups.goo) |
| [Dictionary projections](../tests/conformance/dictionary_projections.rs) | Missing type information, lexical names, windows, early exits and [saved lists across host collection](../tests/fixtures/dictionary_projections.goo) |
| [Dictionaries from keys](../tests/conformance/from_keys.rs) | Typed aliases, evaluation order, receiver selection and [shared values held by hosts](../tests/fixtures/from_keys.goo) |
| [Lookup defaults](../tests/conformance/get_default.rs) | Missing keys, eager defaults, saved callbacks, type inference and [host lookups](../tests/fixtures/get_default.goo) on large projected ranges |
| [Collection conformance](../tests/conformance/collections.rs) | Typed dictionaries, generic values, set algebra, ordering and thousands of duplicate keys |
| [Translation tables](../tests/conformance/translation.rs) | Simultaneous replacement, deletion, view bounds, constants and [host dictionaries and buffers](../tests/fixtures/translation.goo) across collections |
| [Tab stops](../tests/conformance/expandtabs.rs) | Combining marks, line resets, size bounds and [host inputs](../tests/fixtures/expandtabs.goo) larger than the output limit |
| [Field padding](../tests/conformance/padding.rs) | Alignment, signs, constants, evaluation order and encoded size limits on [text, buffers and views](../tests/fixtures/padding.goo) |
| [Case methods](../tests/conformance/case_methods.rs) | Full folding, title and swap rules, final sigma, cross-block context, early exits and expansion limits |
| [Hexadecimal floats](../tests/conformance/hex_floats.rs) | Exact round trips, rounding boundaries, aliases, signed zero, long inputs, special values and syntax errors |
| [Rounding](../tests/conformance/round.rs) | Ties, decimal precision, argument order, exceptional values and [host tests](../tests/fixtures/round.goo) for signed zero and magnitude limits |
| [Modular powers](../tests/conformance/modular_powers.rs) | Signed moduli, inverses, large exponents, failure paths and all [integer signatures](../tests/fixtures/modular_powers.goo) |
| [Paired division](../tests/conformance/divmod.rs) | Promotion, signs, evaluation order, name resolution and failures. [Host tests](../tests/fixtures/divmod.goo) cover native tuples, magnitude limits and collection |
| [Integer ratios](../tests/conformance/ratios.rs) | Exact fractions, numeric fields, signed zero, nonfinite values, side effects and member lookup |
| [Integer bases](../tests/conformance/integer_bases.rs) | Prefix selection, separators, signs, type inference, explicit bases, Unicode input, buffer views and output limits |
| [Integer bytes](../tests/conformance/integer_bytes.rs) | Width, order, sign, exact magnitude limits, default arguments, constants and sequence inputs |
| [Hexadecimal bytes](../tests/conformance/hex.rs) | Qualified constructors, aliases, evaluation order, view offsets, grouping direction, invalid data and size limits |
| [Identifiers](../tests/conformance/identifiers.rs) | [Every Unicode scalar in each position](../tests/fixtures/identifiers.goo), keywords, combining marks, long strings and package shadowing |
| [Character tests](../tests/conformance/character_tests.rs) | Empty and mixed sequences, numeric levels, constants, block boundaries, sliced views and call resolution |
| [Characters](../tests/conformance/characters.rs) | Every Unicode scalar’s upper and lower mappings against constant evaluation, code point and octet round trips, sigma context, expansion limits and name resolution |
| [Primitive conformance](../tests/conformance/primitives.rs) | Mixed arithmetic, 12,798 complex results, bytes, singleton narrowing, guard exits and runtime failures |
| [Frontend](../tests/check.rs) | Package order, cycles, type errors, inference, narrowing, duplicate locations and expansion limits |
| [Public overload groups](../tests/packages/public_overloads.rs) | Visibility, scope, [host wrappers and packed calls](../tests/cli/public_overloads.rs), [binary equivalence](../tests/order.rs) |
| [Public re-exports](../tests/packages/reexports.rs) | Cycles, shared dependencies, privacy, [host exports](../tests/cli/dependencies.rs), [type paths](../tests/cli/modules.rs) and [artifact identity](../tests/order.rs) |
| [Package diagnostics](../tests/packages.rs) and [linked execution](../tests/cli/dependencies.rs) | Cycles, import visibility, private names, host exports and source-independent execution |
| [Private row callbacks](../tests/row_callbacks.rs) and [execution](../tests/conformance/row_callbacks.rs) | Tuple elimination, escape and sharing, nested projections, evaluation order and stable public signatures |
| [Bound methods](../tests/conformance/bound_methods.rs) | Capture time, aliases, defaults, argument order, generic method selection, field names, code sharing, wide calls and [12,000 saved receivers](../tests/fixtures/callbacks.goo) |
| [Receiver methods](../tests/conformance/methods.rs) | Evaluation order, callbacks, built-in and field names, nested calls, enum recursion, [equivalent call artifacts](../tests/order.rs) and captured receivers |
| [Associated functions](../tests/conformance/associated.rs) | Split implementations, `Self`, generic aliases, overloads, recursion, defaults, cross-package visibility and [host wrappers](../tests/fixtures/associated.goo) |
| [Package order](../tests/order.rs) | 64 permutations of 102 declarations and 16 relocated dependency graphs preserve application and test artifacts across four binary formats |
| [Example comparisons](../tests/reproduce.ts) | Standalone and nested package discovery, duplicate package names, temporary output, binary differences and failing tests in either checkout |
| [CLI](../tests/cli.rs) | Scaffolding, every guide program, host samples, empty-PATH builds, package tests and byte-identical reordered builds |
| [Conformance](../tests/conformance.rs) | Same checked program on Wasm and CPython, optional native comparisons, signed arithmetic against a Rust oracle, recursion, control flow, Unicode and traps |
| [WebAssembly](../tests/wasm.rs) | Binary validation, WASI startup, pure libraries, automatic collection, root tracing, host retention, immutable globals and output |
| [CPython](../tests/python.rs) | Header, disassembly, standalone startup, import without source, public names and scalar checking |
| [Native](../tests/native.rs) | Executables, shared libraries, call boundaries and GC handles |
| [Python hosting](../tests/native_python.rs) and [extension modules](../tests/extensions.rs) | Live Python objects, conversions, exceptions, recursive calls and cleanup |
| [Python names](../tests/cli/python_names.rs) and [contexts](../tests/cli/contexts.rs) | Lexical imports, keyword member names, descriptor order, block exits and suppression |
| [Numerical kernels](../tests/kernels.rs) | Scalar semantics, C buffers, optional PTX, PyTorch comparisons and model updates |
| [Byte transformer](../tests/byte_lm.py) and [CUDA replay](../tests/replay.py) | Independent reference, mixed precision, saved weights, sampler state and [training throughput](../scripts/benchmark_training.ts) |

## Proposing changes

Start at the [RFC index](../rfcs/README.md) for changes to the language or its observable behavior. Include a small runnable program, a rejection case, and tests for each affected backend. Maintain two-space indentation in every source language, keep Python code under `tests/` or `examples/`, and use Bun for maintenance. Use Conventional Commits and track the work in Gantodo.
