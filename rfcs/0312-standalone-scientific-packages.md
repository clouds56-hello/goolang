# RFC 0312 · Standalone array and data frame packages

**Status** Implemented
**Opened** 2026-12-29
**Related work** [Python bindings](0309-numpy-polars-bindings.md), [native calls](0310-native-bindings.md), [managed native objects](0311-native-objects.md)

## Problem

[Batch fitting](../examples/batch_fit/src/fit.goo) takes a lazy query,
filters observations, builds a design matrix and fits a line. Can we
keep that program and its tests unchanged on a machine without Python?
A kernel that computes a single statistic still leaves the application
dependent on the library that creates and stores the data.

Python callers want to try the same implementation with ordinary
`import numpy` and `import polars` statements. They need a separate
way to select it.

## Guide

[Model search](../examples/model_neighbors/src/main.goo) ranks models
by distance from a target latency and memory budget. Its
[manifest](../examples/model_neighbors/Goo.toml) selects both packages.

```toml
[package]
name = "model_neighbors"
version = "0.1.0"

[dependencies]
numpy = { path = "../../packages/standalone/numpy" }
polars = { path = "../../packages/standalone/polars" }
```

The imports stay `use mod numpy::arrays as np;` and
`use mod polars::frames as pl;`. The distance calculation uses
column selection, broadcasting and a reduction across each row.

```rust
  let features = candidates.select(["latency_ms", "memory_gib"]).to_numpy();
  let scale = np::array([1.0, 4.0]);
  let delta = (features - query) / scale;
  let distances = np::sqrt((delta * delta).sum(axis: 1));
```

From the repository root on a [native host](../docs/native.md#call-rust-or-c-from-goo),
build the Rust archive once and run the program.

```sh
cargo build --locked --release --manifest-path packages/standalone/Cargo.toml
goo run examples/model_neighbors -t native
```

```text
medium 0.50
small 1.00
```

Apply the same two dependency paths to
[batch fit](../examples/batch_fit/Goo.toml) to run it with `-t native`.
To use installed Python libraries, choose `../../packages/numpy` and
`../../packages/polars` and run with `-t python`.

A Polars `Series` cannot serve directly as an `Array`. In
`fn wrong(x: Series) -> Array { x }` replace `x` in the body with
`x.to_numpy()`. Use `x.to_numpy(allow_copy: false)` if a copy would
be a problem.

## Rules

- Package selection happens in `Goo.toml`. Both standalone packages
  link the same archive. The Polars dependency on NumPy must resolve
  to the same package as the application's NumPy dependency so their
  array types agree. The compiler has no import special cases for
  these names.
- The default Cargo build contains the [array implementation](../packages/standalone/src/array.rs),
  [linear algebra](../packages/standalone/src/linalg.rs) and
  [Rust Polars adapter](../packages/standalone/src/table.rs). A native
  executable can build and run with no interpreter. `goo check` needs
  only the Goo declarations. Rebuild the archive after Rust changes.
- A managed array has a dtype, dimensions, signed strides and a
  storage offset. Transpose and basic slicing create views. Reshape
  uses a view when the strides permit it. Writes through a writable
  view change its source. Copying separates storage. Overlapping
  assignments read the original values.
- An array of booleans selects matching leading dimensions. Each true
  entry copies the corresponding block of trailing elements. A mask
  covering every dimension produces a vector. In Goo use `a.filter(m)`
  to gather values and `a[m] = value` to update them. A scalar index
  read still returns `float`. Use `.boolean(i)` for a boolean and
  `.integer(i)` for an exact integer. Python uses `a[m]` for both reads
  and writes.
- A frame keeps its Polars columns. Expressions describe a query and
  `collect` executes a lazy plan. A compatible dense column can back
  a read-only array even after the frame goes away. A writable result,
  null conversion, combining separate columns or combining chunks
  can require allocation. `allow_copy: false` rejects required copies.
  Constructing a Series from an array takes a snapshot, so subsequent
  writes through an alias cannot mutate the column.
- Invalid indices, incompatible shapes, missing columns, unsupported
  conversions and numeric overflow use [typed failures](0311-native-objects.md#failure).
  Goo callers can capture them with `#try`. An optional PyO3 adapter
  translates errors to Python exceptions and exposes the same Rust
  data structures through classes in `numpy` and `polars`.
- Python import selection is explicit and local to one child process.
  Both entry points must load the same binary so that `to_numpy()`
  and `numpy.ndarray` agree on the Python class. The launcher leaves
  installed packages alone. There is no implicit fallback.
- For a [Python batch callback](../docs/python.md#calibrate-scores-in-a-lazy-polars-query),
  the plan retains the callable. The declared result type lets Polars
  plan the query without running the callback. Collection releases the
  interpreter lock while the plan runs. A worker attaches to the
  interpreter for each call. An exception crosses back to the collecting
  caller with its original type. The native Goo archive has no Python
  callback dependency.

## Alternatives and costs

The Python bindings retain access to the full upstream ecosystem.
Using the NumPy C API also keeps existing Python arrays alive across
native calls. Both require a Python host. Building a separate array
implementation costs compilation time, disk space and ongoing work on
numerical behavior. We use [faer](https://docs.rs/faer/0.24.4/faer/)
for matrix operations and the Polars Rust engine for queries and
Parquet. The two adapters share the algorithms and storage rules.

## Compatibility

This decision covers the [documented operations](../packages/standalone/README.md)
used by the tested source programs. Real NumPy and Polars stay available
as separate dependencies. Native handles and checked Python views have
different representations. Code using `PyObject` or importing Python
modules directly needs a Python host. The bytecode and Wasm backends
cannot link the archive.

The optional Python modules target source compatibility on CPython.
They do not provide the NumPy C API, full scalar hierarchy, complete
module trees or wheels. A third-party extension compiled for NumPy
still needs its supported NumPy distribution.

## Verification

The [CLI checks](../tests/cli/standalone.rs) copy the original package
tests and both programs, switch manifests and compare output. They
also check type errors without a library, inspect the executables for
a Python dependency, run the existing Python clients under isolated
imports and exchange Parquet files in both directions.
The [package guide](../packages/standalone/README.md#verify-the-swap)
gives the build and test commands.

## Open questions

Future work includes additional dtypes, indexing and schema options,
a distribution layout for Python environments, and a decision on
which external binary consumers need support. No global import
replacement or binary compatibility promise follows from this RFC.

## Decision and evidence

The acceptance case is a change of dependency paths with all of
`batch_fit` intact. A second application, independent
[Python program](../tests/fixtures/standalone_science.py) and
[storage and solver tests](../packages/standalone/tests/numeric.rs)
exercise the public operations beyond that workload. The tests cover
multiple targets, rank deficiency, views and aliasing, error handling,
queries and file interchange.
