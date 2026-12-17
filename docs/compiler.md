# Working on the compiler

The Cargo package `goolang` supplies the `goo` binary and a Rust library. The compiler uses safe Rust. It emits both binary formats in process, with the small [WebAssembly host](../src/wasm/run.js) embedded for local execution.

## Build and verify

Build from the repository root with a current stable Rust toolchain, Cargo, rustfmt and Clippy. To run the complete tests install Bun, Node.js with WASI Preview 1 support, and one of CPython 3.12, 3.13 or 3.14. The test harness detects the selected test runtime's version. Production builds select an explicit bytecode format.

```sh
rustup target add wasm32-unknown-unknown
cargo build --locked
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
cargo test --locked
```

Building the compiler also builds the [managed runtime](../runtime/src/heap.rs) for `wasm32-unknown-unknown`. The [build script](../build.rs) embeds three variants into `goo`. Packages that only use the collector get the smallest variant. The next adds scalar and collection operations. Reachable dynamic Unicode conversions and character tests that need property data select the version with Unicode tables. The [Wasm linker](../src/wasm/managed.rs) merges runtime and application sections, adjusts call indices for the optional WASI import and shares the indirect call table. Users running `goo build` need only the compiler.

The [Wasm collector](../runtime/src/heap.rs) scans root frames and host buffers in place. It marks an object the first time a word points to its base address. Only marked objects with fields need a place on the work list. Repeated references and cycles add no more entries for an object. The allocation map stays intact until tracing finishes, so the collector can follow references without copying the objects' contents.

The [Bun verification script](../scripts/verify.ts) also checks source placement, indentation and local Markdown links. Run it with the interpreters installed on your machine. It runs the full suite once, then repeats the CLI, conformance and bytecode tests for each additional interpreter.

```sh
bun run scripts/verify.ts
bun run scripts/verify.ts --release python3.12 python3.13 python3.14
```

Use `--offline` with a populated Cargo cache. Set `GOO_PYTHON` for a custom test runtime or give its path as a positional argument to the script. To run a single example during development, try `cargo run --locked -- run examples/parity`. Inspect generated code with `cargo run --locked -- ir examples/checkout`.

### Compare example binaries

Build both profiles before running [the example comparison](../scripts/reproduce.ts). The script uses the binaries under `target/debug` and `target/release`. It takes the same interpreter paths as `verify.ts`. Without arguments it uses `GOO_PYTHON` or `python3`.

```sh
cargo build --locked
cargo build --locked --release
bun run scripts/reproduce.ts
bun run scripts/reproduce.ts --debug-root ../clean-goo python3.12 python3.13 python3.14
```

The last command uses the examples and debug compiler from another checkout. Build the debug compiler there first. Both checkouts must contain the same examples. A package counts once even if it has several source files. Nested packages, libraries and loose `.goo` files are discovered independently.

The script compares Wasm and all three CPython formats byte for byte in a temporary directory. It runs the matching application files on Bun, Node.js and each supplied Python interpreter and compares raw output. It also validates library modules, checks that Python libraries start quietly, compares the two test lists and runs every registered suite with both compilers. The first difference reports the example and byte offset. Files in existing build directories stay in place.

## Compilation path

1. [Package discovery](../src/package.rs) finds the enclosing manifest and sorts member paths for reproducible diagnostics. The [lexer](../src/lexer.rs) and [parser](../src/parser.rs) process each file independently. A span contains the file index and two UTF-8 byte offsets.
2. [Resolution](../src/resolve.rs) groups all declarations before looking up a single body. A dependency graph orders aliases and constants, detecting cycles with an explicit stack. Each caller sees its own declarations and the names it explicitly imports. Function IDs follow names and signatures, so source reordering preserves generated code.
3. The [checker](../src/check/mod.rs) checks every body, resolves overloads, infers generic arguments, checks match coverage and lowers expressions to [structured intermediate code](../src/ir.rs). Closures become functions with explicit environments. Branches, loops and early returns are shared between both backends. The [loop checker](../src/check/loops.rs) tracks exit targets in lexical order. Each `break` value goes through the ordinary expression checker and into a common result register before the branch. A loop with no value-producing exit has the internal bottom type.
4. The checker reserves [comparison and display helpers](../src/check/generated.rs) before expanding their fields. Recursive types can refer to their own helper and repeated comparisons share a single definition.
5. The [linker](../src/link.rs) retains functions reachable from exports and the entry point. Test mode selects only the matching tests as roots. The [tail-call pass](../src/link/tail.rs) rewrites eligible recursive calls into loops and preserves argument values through parallel assignment. The [local allocation pass](../src/link/locals.rs) reuses slots for temporaries with disjoint lifetimes, keeping loop inputs live across each iteration.
6. The [WebAssembly emitter](../src/wasm/mod.rs) selects runtime helpers, lays out static data, and encodes functions and exports. The [CPython emitter](../src/python.rs) assembles versioned instructions and serializes the module as a standalone `.pyc`. See the [target guide](targets.md) for host interfaces and limits.

The linker visits the entry point and exports in signature order, then follows calls and closures breadth first. It keeps reachable declarations in signature order and places generated functions after them in order of discovery. An unused function can request a shared comparison, display or method helper during checking. That request has no effect on the order of linked helpers. Their names use the linked function index, as in `$lambda2`. The `$` prefix keeps compiler-generated labels distinct from source names in the IR, Wasm name section and Python tracebacks. The [order tests](../tests/order.rs) compare application and test binaries before and after adding an unused module.

The parser records each `impl` function with its owner and block parameters. The resolver keeps the type’s member names separate from package names and checks the defining package before accepting an implementation. The [call checker](../src/check/calls/targets.rs) substitutes an alias’s type arguments into the signature, then binds the function’s own parameters. A projection changes the types visible at a call site. All aliases use the same function body and identifier. Package exports remain the only host entry points.

For a [receiver method](../rfcs/0057-receiver-methods.md), the parser gives `self` the current `Self` type. The [resolver](../src/resolve.rs) checks that overloads agree on whether they take a receiver. The [call checker](../src/check/calls/uniform.rs) uses the first positional argument’s static type to look for a receiver method in either spelling. The fallback searches lexical bindings and file imports. The prelude can consume a traversal directly or pass an ordinary receiver to a method. The [argument checker](../src/check/calls/direct.rs) reuses the receiver register and calls the same function as a type-qualified call. Named arguments still refer to their original parameter positions. The [preview](../src/check/related/arguments.rs) skips positions whose parameters are already known so a chain of generic calls visits each receiver once.

Receiver lookup can establish that a value is a list without knowing its element type. For instance, an unrelated `serve(self)` method must leave the expected element type available to `serve({ [b"tea" for _ in range(2)] })`. If the program indexes that list, the element might have a method of its own. The [type preview](../src/check/related.rs) defers that decision to ordinary checking. It follows [lexical scopes](../src/check/related/scopes.rs) inside blocks, branches and nested expressions, including names shadowed by a pattern whose input is still unknown. The same projection follows callbacks chosen by branches or loop exits. A type parameter left open for context is distinct from a component that might hide a concrete method. Only fully resolved types can become hints for ordinary checking.

A [bound method](../rfcs/0058-bound-methods.md) becomes a closure with one captured value. The [generated forwarding function](../src/check/generated.rs) reads that receiver from its environment and passes it at argument zero of a direct call. The compiler generates one private function per selected method and reuses it across instantiations. Plain field reads keep precedence. The linker prunes unreachable methods and forwarding functions.

For a [record update](../src/check/data.rs), the checker first looks for concrete type arguments in the surrounding context or the base. The [read-only preview](../src/check/related/scopes.rs) follows block bindings, branches and patterns under the same work limit as other literal inference. Each block extends a single local scope. Ordinary lowering evaluates the explicit fields and then the base, reads just the missing fields and packs the result in declaration order. An update with no explicit fields returns the base directly.

The [parser](../src/parser.rs) recognizes `<<=`, `>>=` and `**=` by looking for an adjacent equals sign in a statement. This leaves the closing angles of `Option<Option<T>>` available to the type parser even when the initializer follows immediately.

The [assignment checker](../src/check/assignment.rs) snapshots a mutable local before lowering an index or a pair of slice bounds. A compound update reads the current element before evaluating the right operand. Dictionary insertion uses the existing [table operations](../src/check/collections.rs). The [Wasm sequence evaluator](../runtime/src/evaluate/sequence.rs) copies the outer list into traced storage or copies a byte array into an atomic buffer. The [CPython emitter](../src/python/emit.rs) updates a fresh native copy with an integer index or a slice.

[Slice assignment](../src/check/sequences.rs) shares the interval checks used by reads. The checker lowers the replacement before checking the bounds, then compares its length with the capacity remaining after removal. This avoids overflowing intermediate sums. Wasm copies the prefix, replacement and suffix into one result. A view supplies an offset into the underlying buffer. CPython applies `__setitem__` with a native slice to the copy.

The [list operators](../src/check/list_ops.rs) check the type of each operand and preserve its evaluation order. Repetition compares the count with the limit divided by the nonzero length before converting an arbitrary-precision count to `i32`. The [Wasm helpers](../src/wasm/runtime.rs) copy slots into traced storage. Repetition doubles the filled prefix and copies any final partial block. The [CPython emitter](../src/python/emit.rs) uses native addition and multiplication.

The [callback context](../src/check/context.rs) carries an optional type for each parameter and for the return value. Blocks pass it to their tail and branches pass it to their results. The [preview](../src/check/related/callbacks.rs) can read an explicit parameter annotation on a later branch. It shares the 65,536-step budget across all missing inputs of a generic callback. When the budget runs out, ordinary source-order inference and its diagnostics apply. The [lambda checker](../src/check/calls.rs) resolves all input types before lowering the body. For [destructuring parameters](../rfcs/0050-lambda-patterns.md), reserve the environment and every argument register before projecting the first field. Each argument uses the same [pattern checker](../src/check/patterns.rs) as an ordinary `let` binding. A callback still receives one value per argument.

The [direct call checker](../src/check/calls/direct.rs) aligns each candidate's parameter types with the written arguments. When a single candidate remains and type arguments are implicit, the [result matcher](../src/check/context.rs) uses the same structural inference as a constructor. A failed match discards all substitutions. For a reordered generic call, a [bounded preview](../src/check/related/arguments.rs) can infer a callback input from a parameter declared earlier but written later. Lowering visits the arguments once in source order. Only the final list of registers is rearranged, so a guard can narrow a later argument and tail calls still have their ordinary positional layout.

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

The [real number formatter](../runtime/src/scalar/format/real.rs) rounds a binary64 magnitude directly to decimal digits. General format moves the point in that rounded coefficient when fixed notation applies. Even the smallest subnormal needs at most 1,074 fractional places. The formatter counts any further zeroes before allocating space for them. Native bytecode caps precision for general formats that discard trailing zeroes. For large results that retain them, it measures the exact digits first and reserves room for the extra zeroes.

A [complex field](../rfcs/0079-complex-formats.md) uses the same digit generation twice when both components are visible. A preview with precision 1,075 has at least that many characters per visible finite component. All other characters combined, including the grouped whole parts, occupy fewer than 1,075 positions. Dividing the preview length by 1,075 therefore gives the number of components that need additional zeroes.

The [padding routine](../runtime/src/scalar/padding.rs) measures alignment in Unicode scalars or octets. It checks capacity in bytes before building the result. The compiler uses it for constants and Wasm uses it for calls. [CPython](../src/python/emit/limits.rs) checks the size of the input plus the encoded fill repeated for the missing width, then calls the native method.

[Tab expansion](../runtime/src/scalar/tabs.rs) counts columns since the previous tab, carriage return or newline. One pass checks the exact encoded length, and a second writes the result. For [CPython](../src/python/emit/tabs.rs), a single helper per input family first checks a bound from the number of tabs. It scans the positions only when necessary. Wasm reads [long inputs](../runtime/src/evaluate/text/input.rs) in blocks when removing tabs.

The [runtime build script](../runtime/build.rs) generates Unicode 16.0 [case mappings](../runtime/src/casing.rs) and disjoint ranges for significant cased and case-ignorable characters. The [bytecode emitter](../src/python/emit/casing.rs) links just the tables used by a program on CPython 3.12 and 3.13. Default case folding uses the common and full entries from the [pinned Unicode data](../runtime/data/README.md). CPython 3.14 uses its native Unicode 16.0 methods.

On earlier interpreters, standard library `re` substitutions handle final sigma and the starts of titlecased runs. Grouping substitutions into blocks bounds the number of temporary strings held at once. Each block takes up to 4,096 scalars and extends through the current run. For a title the run continues through all cased scalars. For sigma it also includes case-ignorable scalars. The next block therefore starts with an element that resets the relevant context. All patterns are compiler-generated.

[Character tests](../runtime/src/character.rs) combine letter and printable categories with [Unicode numeric properties](../runtime/data/README.md). One 32-bit word records ten flags and the first code point where they apply. Two flags distinguish the start and continuation of an identifier. [Wasm](../runtime/src/evaluate/text/input.rs) checks up to 8 KiB at a time, ending each block on a scalar boundary. The first character of the second block still uses the continuation rule. A binary view uses the same checked owner, length and offset as a search. [CPython](../src/python/emit/character.rs) uses native methods for text with matching Unicode data, byte strings and byte arrays. On older interpreters the emitter links the Unicode classes a program needs and compiles them once. A contiguous binary view uses a compiled ASCII byte pattern on every version. The patterns contain only compiler-generated classes. Identifier checks match a start character and a possessive repetition of continuation characters against the entire string.

The [local dependency loader](../src/package/graph.rs) visits directory paths breadth first in sorted dependency-key order. Canonical directories determine identity. The shortest logical path breaks ties by key, so directory locations stay out of the binaries. Cycle detection uses an explicit stack. The [import binder](../src/package/imports.rs) indexes module paths before parsing each file. If `model.goo` and `model/Cell.goo` coexist, it scans the type headers of `model.goo` before parsing any calls and reuses those tokens to parse the file. A declaration of `Cell` can then protect `model::Cell::new()` from being redirected to a sibling file. It collects declarations before binding the imports of each individual file. Type lookup, constants, calls and patterns use the declarations and imports visible at the reference. A qualified path consults the destination file’s declarations directly. The package index also gives duplicate names distinct identities and keeps a unique public host name stable when another module adds a private helper. The [module tests](../tests/cli/modules.rs) cover collisions, callbacks and host exports.

The [import parser](../src/parser/imports.rs) identifies imported names that could hide a file. It tracks opening braces so that a later import can guide parsing of an earlier path in the same block. The [syntax tree](../src/syntax.rs) keeps file imports in `Module.imports` and the declarations for each local scope in `Module.block_imports`. The resolver binds outer blocks before their children. For each imported name it records the new binding at the opening brace and restores the previous binding after the closing brace. Finding the last change at or before a reference takes a single ordered lookup for that name. The lookup uses the original file and byte offset even in a generated closure or default initializer. [Block imports](../rfcs/0086-block-imports.md) add no instructions or captures.

The [ordering checker](../src/check/calls/ordering.rs) evaluates sorting keys once in input order. The [Wasm implementation](../runtime/src/evaluate/table.rs) stably sorts integer row positions. For larger scalar keys it groups equal values, caches repeated addresses and fills each group in input order. The [Python emitter](../src/python/emit.rs) can sort items directly or sort indices by saved keys. For calls with keyword arguments it uses [`KW_NAMES` in CPython 3.12](https://docs.python.org/3.12/library/dis.html#opcode-KW_NAMES) and `CALL_KW` in [3.13](https://docs.python.org/3.13/library/dis.html#opcode-CALL_KW) and [3.14](https://docs.python.org/3.14/library/dis.html#opcode-CALL_KW).

The [row optimization](../src/link/rows.rs) runs after reachability and before tail rewriting and slot reuse. When a caller builds a tuple immediately before invoking a private callback, it can pass the component registers in place of the tuple. The linker checks for one reference to the function, one invocation of the closure and one use of the tuple. The callback may read individual fields, including several reads of the same field. Each projected register must have one definition. Keeping the whole tuple, as a filter does for matching rows, preserves its original representation.

This transformation leaves the environment in slot zero, shifts later parameters and temporaries, and redirects reads of each projected value to the matching parameter. Adjacency ensures that another expression cannot change a component before the call. Even an ignored component is evaluated. The linker widens a call to at most 16 parameters and removes up to eight adjacent packs. All other calls keep their existing signatures. Both targets consume the same linked representation.

The [loop checker](../src/check/loops.rs) resolves each label to its nearest visible loop. For a nonlocal branch, `BreakTo(n)` and `ContinueTo(n)` skip `n` inner loops. [Wasm](../src/wasm/code.rs) calculates the branch distance from the current nesting and the target header, including conditional blocks. [CPython](../src/python/emit.rs) keeps the header and exit of each open loop for jump assembly.

The [traversal code](../src/check/traversal.rs) builds a loop over a single logical index. Each string input advances a separate offset in its native storage units. Direct uses of `enumerate`, `zip` and `reversed` combine input lengths and read one row per iteration. A reversal reflects the row index around the last complete row. A string cursor starts at the matching boundary between scalars, then steps forward or backward in UTF-8 on Wasm and in scalar positions on Python. When a loop immediately destructures a row, the pattern checker reads the matching component registers directly. A name that retains an entire tuple or subtuple still gets a packed value. A saved result collects the rows into a normal list.

[Queries](../src/check/calls/queries.rs) consume a direct traversal without saving all its rows. Length reads the computed row count. The index check runs before translating any position. `get` builds an optional result only for the selected row or the empty case. Folds and predicates use the same traversal as a loop. A filter grows its own list when an item passes.

[Search](../src/check/calls/search.rs) uses the same traversal loop. The loop advances its index before a callback can continue, so `position` subtracts one from the next index on a match. `find_map` returns the selected option directly. `filter_map` reads a payload only in the present branch and grows the list as needed. The [callback type preview](../src/check/related/callbacks.rs) uses the shared inference budget.

[Value search](../src/check/calls/values.rs) visits only the requested row interval. A search value can fill missing element types, including inside `zip`. When an overload must be selected first, the checker holds its instructions until the receiver has run. The [type preview](../src/check/related/loops.rs) tracks the names introduced by a comprehension's generators and guards. Ordinary rows use the language's equality operations. A required position passes through `RequirePosition`, which traps on Wasm and raises `ValueError` on CPython for a miss.

A compact range has at most one matching row. `RangePosition` yields the original position or `-1`. The [Wasm runtime](../runtime/src/evaluate/sequence.rs) uses an `i64` difference. The [Python emitter](../src/python/emit.rs) tests integer membership before calling the range's `index` method. For another numeric type the checker projects a possible `i32` only after a bounds check, then verifies equality with the original value. The generated code subtracts the window offset and checks alignment with the stride. For a reversed traversal it reflects the search bounds before testing the position. This keeps the arithmetic within `i32` even when the candidate is outside the window.

[Fallible iteration](../src/check/calls/fallible.rs) keeps the current wrapped accumulator for `try_fold`. The other operations grow a private list as successes arrive. A failure jumps out of the loop with its original payload. The success list is wrapped once when the traversal finishes. The [callback preview](../src/check/related/callbacks.rs) supplies element and accumulator context without calling the step function.

[Option and Result operations](../src/check/calls/outcomes.rs) use the same tags as `?`. The checker evaluates arguments before the branch, emits payload reads inside the active branch and calls a lazy fallback only on failure. A present item can become a successful result by reusing the same tag and payload. [Type inference](../src/check/related/outcomes.rs) can use a fallback's type to fill the success type of a missing constructor. In a chain, `and_then` preserves the error type and `or_else` preserves the success type. That known component can supply context for a partially typed constructor in the callback.

[Sequence windows](../src/check/traversal/windows.rs) translate a slice of a reversed traversal back into the original row order. Each new slice adjusts the starting offset and length. Text cursors retain the scalar count of the complete string, so reversing a prefix starts at that prefix's end. Contiguous range windows use a smaller progression. Its last boundary uses the existing stop value to avoid computing an out-of-range step.

A `step_by` traversal maps a row position `i` to `offset + stride * i` after any reversal. When sampling from the end, the remainder of `(length - 1) % step` gives the lowest selected position in the previous traversal. The checker multiplies successive strides only when two or more rows remain. In that case the difference between two selected positions fits `i32`. [Sampled text cursors](../src/check/traversal/cursors.rs) track the previous scalar index and native offset. Wasm moves by the signed difference between successive reads and allocates only the requested characters. CPython can use the scalar index directly.

[Range reductions](../src/check/calls/ranges.rs) check zero membership for `any` and `all` without predicates. On a sampled range, the checker also tests whether the original position of zero lies inside the window and aligns with the stride. An exact sum uses the two selected endpoints, so even a difference outside `i32` is representable. For a length `n`, an `i32` sum divides the even factor in `n * (n - 1) / 2` before multiplying with wrapping arithmetic. An `int` sum uses a shared private helper. It checks the total at a sign change as well as at the end to preserve the scalar size limit. Sums involving floating-point numbers keep the original order of addition.

The [context selector](../src/check/context.rs) searches for a single compatible union member. With no expected type, the [related literal checker](../src/check/related.rs) can combine partial type information from neighboring expressions. This read-only pass cannot allocate compiler registers or create closures. Only a complete, validated type can enter ordinary checking.

The [pattern checker](../src/check/patterns.rs) records tests and bindings as paths through fields. It tests variants before reading any payloads. Conditional bindings defer new locals until the test succeeds. For `let ... else` the [control flow checker](../src/check/control.rs) requires every path through the failure block to exit. The [coverage analysis](../src/check/patterns/coverage.rs) specializes earlier unguarded arms one field at a time. A row with no tests left covers every remaining possibility. If no row remains, the choices leading to that point describe a missing case. Untested recursive fields stay opaque.

Each [match arm](../src/syntax.rs) has a slice of guard conditions. An empty slice contributes the pattern to coverage. The [checker](../src/check/patterns.rs) tests the arm pattern before evaluating any guard and checks a single copy of the arm body. [Type inference](../src/check/related/scopes.rs) tracks both the types and mutability of pattern bindings, so it can use the result of a successful type test on an immutable local inside a nested match.

The [parser](../src/parser.rs) stores a chain of tests as a slice in `ExprKind::If` and `StmtKind::While`. For an [if chain](../rfcs/0070-condition-chains.md), the checker guards each later test with a shared boolean. Each step first projects the preceding successful bindings. The final branch projects the last bindings and has one alternative in the outer scope. A loop emits a break on failure and a comprehension emits a continue. The [type preview](../src/check/related/scopes.rs) follows these scopes when inferring a branch or loop result.

The [integer pattern checker](../src/check/patterns/integers.rs) converts integer endpoints to half-open intervals. It handles the signed limits separately and uses exact arithmetic for `int`. The generated comparisons need no iteration. For an integer subject, [coverage](../src/check/patterns/coverage/integers.rs) merges adjacent and overlapping intervals in an ordered map. Guarded alternatives track their own intervals until the guard. For nested fields the checker splits each candidate at the relevant endpoints and explores one interval at a time, preserving tests on the remaining fields.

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

## What the checks cover

| Suite | Evidence |
| --- | --- |
| [Scalar semantics](../runtime/src/scalar/tests.rs) | Numeric comparisons, checked conversions, display, and operation signatures |
| [Default arguments](../tests/defaults.rs) and [execution](../tests/conformance/defaults.rs) | Omitted arguments, order of effects, declaration scope, fresh [host values](../tests/fixtures/defaults.goo) and a 1,050-parameter chain |
| [List operators](../tests/conformance/list_ops.rs) | Mixed-width counts, literal context, size checks and [shared host rows](../tests/fixtures/list_ops.goo) |
| [Shift and power assignments](../tests/conformance/shift_assignments.rs) | Adjacent generic types, evaluation order, [fixed and arbitrary precision](../tests/fixtures/shift_assignments.goo), negative counts and large results |
| [Slice assignment](../tests/conformance/slice_assignment.rs) | Insertion, deletion, overlapping views, early exits, length limits, [host buffers and closures](../tests/fixtures/slice_assignment.goo) |
| [Indexed updates](../tests/conformance/indexed_updates.rs) | Snapshot semantics, compound read order, missing keys, early exits, [host inputs and retained copies](../tests/fixtures/indexed_updates.goo) |
| [Record updates](../tests/conformance/record_updates.rs) | Source order, [diagnostics and field reads](../tests/record_updates.rs), generic bases, nested updates and [host sharing](../tests/fixtures/record_updates.goo) |
| [Callback context](../tests/conformance/callbacks.rs) | Partial signatures, nested branches, source order and [captured values retained across collection](../tests/fixtures/callbacks.goo) |
| [Named calls](../tests/conformance/named.rs) | Generic callbacks, effects, early exits, overloads, tail calls and retained [host results](../tests/fixtures/named.goo) |
| [Type argument checks](../tests/specialization.rs) and [execution](../tests/conformance/specialization.rs) | Erased signatures, caller parameters, overloading, [result context](../tests/conformance/result_context.rs), partial callback context and explicit collection types |
| [Alias analysis](../tests/aliases.rs) and [execution](../tests/conformance/aliases.rs) | Transparent layouts, fixed and repeated arguments, recursive definitions, key checks and type growth |
| [Loop labels](../tests/conformance/loop_labels.rs) | Shadowing, crossings through guards and comprehensions, 56 nested loops and [binary comparisons](../tests/order.rs) after renaming |
| [Loop expressions](../tests/conformance/loop_expressions.rs) | Break targets, result types, early exits, nested control, default arguments and [captured iteration values](../tests/fixtures/loop_expressions.goo) after collection |
| [Range coverage](../tests/range_patterns.rs) and [execution](../tests/conformance/range_patterns.rs) | 4,603 subsets compared with enumeration, nested coverage limits and [host comparisons](../tests/fixtures/range_patterns.goo) across integer widths |
| [Whole-value bindings](../tests/conformance/at_bindings.rs) | Type annotations, nested projections, traversal order, [tuple packing](../tests/patterns.rs) and [retained closures](../tests/fixtures/at_bindings.goo) |
| [Match guards](../tests/conformance/match_guards.rs) | Captures, shadowing, typed unions, coverage and [short-circuit effects](../tests/fixtures/match_guards.goo) for overlapping alternatives |
| [Condition chains](../tests/conformance/condition_chains.rs) | Effects, captures, loop exits, narrowing, defaults, [branch depth](../tests/patterns.rs) and [host callbacks](../tests/fixtures/condition_chains.goo) |
| [Conditional bindings](../tests/conformance/conditions.rs) | Scoped names, repeated input effects, nested loops, propagation and tail calls |
| [Pattern analysis](../tests/patterns.rs) and [execution](../tests/conformance/patterns.rs) | 512 sets of boolean patterns, missing examples, typed payloads, recursive values and guard effects |
| [List coverage](../tests/list_patterns.rs) and [execution](../tests/conformance/list_patterns.rs) | 3,072 combinations of flat and nested patterns compared with enumerated boolean lists, guards, rests, typed members and work limits |
| [Reductions](../tests/conformance/reductions.rs) | Truth conversions, callback order and all 16 pairings of numeric element and start types on empty and nonempty inputs |
| [Value search](../tests/conformance/value_search.rs) | Whole-item equality, bounds, empty list inference, source order, very large sampled ranges and [host calls](../tests/fixtures/value_search.goo) |
| [Search and projection](../tests/conformance/search.rs) | Effect order, stopped searches, nested empty inputs, mixed-width text, callback captures, [large searches and retained rows](../tests/fixtures/search.goo) |
| [Fallible iteration](../tests/conformance/fallible.rs) | Callback order, discarded prefixes, unchanged errors, type context and retained [host values](../tests/fixtures/fallible.goo) |
| [Option and Result](../tests/conformance/outcomes.rs) | Eager arguments, lazy recovery, 1,001 comparisons with explicit matches and 20,000 retained [host results](../tests/fixtures/outcomes.goo) |
| [Sampling](../tests/conformance/sampling.rs) | Repeated steps, reversed slices, original positions, side effects, [compact reductions and Unicode closures](../tests/fixtures/sampling.goo) |
| [Sequence windows](../tests/conformance/windows.rs) and [host checks](../tests/python.rs) | Every interval of a mixed-width string, strict bounds, 512 range slices and 1,116 sets of range queries |
| [Selection and sorting](../tests/conformance/ordering.rs) | Earliest tied keys, NaN and signed zero, stable ordering, callback order, compact ranges and 150 generated sequences |
| [Iteration](../tests/conformance/traversal.rs) | Single-pass string cursors, direct and saved zipped rows, large ranges, input order, snapshots and name resolution |
| [Contextual typing](../tests/conformance/inference.rs) | Union member selection, constructor templates, nested collection literals, lambda arity, related data, conditional scopes and effect order |
| [Alternatives](../tests/conformance/alternatives.rs) | First-match selection, shared guards, nested alternatives, binding order, captures and tail calls |
| [Lambda patterns](../tests/conformance/lambda_patterns.rs) and [diagnostics](../tests/lambda_patterns.rs) | Nested records, tuples, arity, captured values, duplicate names and wide callback inputs |
| [Destructuring](../tests/conformance/destructuring.rs) | Nested patterns, generic structs, fresh loop bindings, captures and guarded payloads |
| [Collection and data display](../tests/conformance/display.rs) | Record fields, variant tags, nested strings, deterministic ordering, exact size limits and 10,000 formatted pairs |
| [Structural equality](../tests/conformance/equality.rs) | Tags, ordered fields, NaN, membership, shared helpers and 50,000-node comparisons |
| [Comprehensions](../tests/conformance/comprehensions.rs) | Clause ordering, type hints, scoped bindings, sparse results, early exits and 62 nested iterations |
| [Field formats](../tests/conformance/field_formats.rs) | Typed presentations, signs, grouped digits, multibyte fills, [saved values and size limits](../tests/fixtures/field_formats.goo) |
| [Real number formats](../tests/conformance/real_formats.rs) | Decimal rounding, exponent selection, signed zero, percentages and [large precision checks](../tests/fixtures/real_formats.goo) |
| [Complex number formats](../tests/conformance/complex_formats.rs) | Component signs, shared width, compact layout and [combined precision limits](../tests/fixtures/complex_formats.goo) |
| [Interpolation](../tests/conformance/interpolation.rs) | Nested expressions, constant folding, quoted output, control flow and 2,048 adjacent fields |
| [Text and binary methods](../tests/conformance/text.rs) | 2,600 paired text and byte results, whitespace, size limits and non-overlapping patterns |
| [Search patterns](../tests/conformance/search_patterns.rs) | All octets, mixed tuple types, early returns and [host-supplied candidates](../tests/fixtures/search_patterns.goo) |
| [Search bounds](../tests/conformance/bounds.rs) | Absolute positions in Unicode text and binary data, every interval in the sample inputs, matches across blocks and a count-sensitive replacement limit |
| [Lines and partitions](../tests/conformance/splitting.rs) | Directional overlap, all line endings, snapshots, typed triples, missing delimiters and exact field limits |
| [Sequence conformance](../tests/conformance/sequences.rs) | Extreme ranges, buffer sharing, UTF-8 slicing, evaluation order and strict bounds |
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
| [Package diagnostics](../tests/packages.rs) and [linked execution](../tests/cli/dependencies.rs) | Cycles, import visibility, private names, host exports and source-independent execution |
| [Private row callbacks](../tests/row_callbacks.rs) and [execution](../tests/conformance/row_callbacks.rs) | Tuple elimination, escape and sharing, nested projections, evaluation order and stable public signatures |
| [Bound methods](../tests/conformance/bound_methods.rs) | Capture time, aliases, defaults, argument order, generic method selection, field names, code sharing, wide calls and [12,000 saved receivers](../tests/fixtures/callbacks.goo) |
| [Receiver methods](../tests/conformance/methods.rs) | Evaluation order, callbacks, built-in and field names, nested calls, enum recursion, [equivalent call artifacts](../tests/order.rs) and captured receivers |
| [Associated functions](../tests/conformance/associated.rs) | Split implementations, `Self`, generic aliases, overloads, recursion, defaults, cross-package visibility and [host wrappers](../tests/fixtures/associated.goo) |
| [Package order](../tests/order.rs) | 64 permutations of 102 declarations and 16 relocated dependency graphs preserve application and test artifacts across four binary formats |
| [Example comparisons](../tests/reproduce.ts) | Standalone and nested package discovery, duplicate package names, temporary output, binary differences and failing tests in either checkout |
| [CLI](../tests/cli.rs) | Scaffolding, every guide program, host samples, empty-PATH builds, package tests and byte-identical reordered builds |
| [Conformance](../tests/conformance.rs) | Same checked program on both targets, signed arithmetic against a Rust oracle, recursion, control flow, Unicode and traps |
| [WebAssembly](../tests/wasm.rs) | Binary validation, WASI startup, pure libraries, automatic collection, root tracing, host retention, immutable globals and output |
| [CPython](../tests/python.rs) | Header, disassembly, standalone startup, import without source, public names and scalar checking |

## Proposing changes

Start at the [RFC index](../rfcs/README.md) for changes to the language or its observable behavior. Include a small runnable program, a rejection case, and tests for both backends. Maintain two-space indentation in every source language, keep Python code under `tests/` or `examples/`, and use Bun for maintenance. Use Conventional Commits and track the work in Gantodo.
