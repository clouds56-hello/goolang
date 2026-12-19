# RFC 0158 · Process arguments and environment

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Standard library](0140-standard-library.md), [native compilation](0142-native-aot.md), [lazy iteration](0156-lazy-iteration.md), [paths](0157-lexical-paths.md)

## Problem

A training script needs a corpus name and settings. A standalone data
preparation program should be able to accept the same inputs without
importing Python. A library embedded in a Wasm host needs an explicit
contract for requesting inputs.

## Guide

```rust
use std::env::{args, var};

fn main() {
  let mode = var("GOO_SPLIT").unwrap_or("train");
  println(mode, args());
}
```

Save as `split.goo` and run `GOO_SPLIT=eval goo run split.goo -- --limit 10`.

```text
eval ["--limit", "10"]
```

A program option before the separator is parsed by the compiler. Put
the program's flags and positional arguments after `--`. A missing variable
gives `Option::None`. An explicitly empty value gives `Option::Some("")`.

## Rules

- `std::env::args()` returns a fresh `[str]` in command-line order starting
  after the executable or script name. `arg(i)` returns `Option<str>` and
  uses zero-based indices. A negative or missing position gives `None`.
  `goo run` passes everything after the separator verbatim, including empty
  strings, flags and any further separators. Test invocations hide their
  selector and see no program arguments.
- `var(name)` looks up exactly one key at the time of the call. Empty names
  and names containing `=` or a NUL return `None`. No interpolation, shell
  expansion, mutation, implicit numeric conversion or enumeration occurs.
  Inputs are UTF-8. A present value must decode as UTF-8.
- The library uses typed, closed host bindings. In place of a body, a plain
  function may end in `= host::argument;` or `= host::environment;`. The
  exact parameter types are `i32` and `str` respectively. Both return
  `Option<bytes>`. The bytes do not include a terminator. Reject unknown
  bindings, mismatched signatures, methods, generics, overloads, defaults
  and attributes on such a declaration, including unused declarations.
  Bindings are ordinary functions for lookup, type checking, first-class
  use and linking. They cannot name arbitrary symbols or run at compile time.
- CPython bytecode reads `sys.argv` for a running script and `os.environ`
  for variables. These standard modules work in isolated mode. Imported
  modules see no application arguments. Native executables receive
  `argc` and `argv`. Native libraries and extensions have no application
  arguments. Native environment access uses the process environment and
  requires no Python runtime. Settings supplied through the host remain
  external to all compiled artifacts.
- Wasm imports only the operations reached after linking, independently of
  output. A host supplies `goo.argument` and/or `goo.environment`. Each
  takes three `i32` values and returns an `i32`. The first is an index or
  a pointer to a Goo string. A destination and capacity of zero query
  the byte count. Return -1 for a missing value. For a nonempty result the
  module supplies its destination and capacity in a second call. The host
  must respect the capacity and return the same count. Invalid lengths trap.
  The CLI host uses the supplied arguments and process environment.
  Custom hosts can expose a subset or report all keys missing.
- Importing a module without using a host operation imposes no new
  dependency. Pure computation remains free of Wasm imports.

## Alternatives and costs

Depending on Python's `os` module everywhere would require embedding
CPython for basic native tools. Passing every environment variable to a
guest on each lookup would expose unrelated settings. The two-call Wasm
interface lets the guest allocate storage under its own collector and only
request one value. It costs two host calls for a nonempty string.

## Compatibility

No new keyword or prelude name. The new binding form occupies previously
invalid syntax. Existing CLI paths and options remain valid.

## Verification

Run one example on Bun, Node, all three Python hosts and native. Check
Unicode, empty and absent inputs, invalid keys, flags, test selectors,
signature errors, isolated Python execution, library imports and native
linkage. Inspect Wasm imports, override the host, force collections, and
reject inconsistent lengths. Exercise the actual training workload.

## Open questions

Directory access, files, standard input and operating-system errors need
their own host contracts.

## Decision and evidence

Accepted the closed bindings so each host can expose only the inputs
the program requests. [`std::env`](../std/src/env.goo) handles text and
iteration. [Shard paths](../examples/shard_paths.goo) takes program
arguments, and [the trainer](../workloads/byte_lm/src/main.goo) reads
settings through the same library.

The [CLI tests](../tests/cli/process.rs) run this guide, reject invalid
bindings and check argument forwarding on each target.
[Wasm tests](../tests/wasm.rs) check selective imports, collection and
inconsistent lengths. [Python](../tests/python.rs) and
[native](../tests/native.rs) tests cover embedding. The self-review ran
CPython 3.12 through 3.14, Node, Bun and standalone Linux native, including
the standard library and reproducible example builds. CPU training passed
with both the ordinary and generated kernel implementations.
