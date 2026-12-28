# RFC 0309 · Reusable NumPy and Polars bindings

**Status** Implemented
**Opened** 2026-12-28
**Related work** [Python bindings](0165-typed-python-bindings.md), [call signatures](0257-python-call-signatures.md), [named views](0266-named-python-views.md), [fresh containers](0308-python-container-literals.md)

## Problem

A training program reads a Polars column and sends it to NumPy. Each
caller wants the same answer about the type of `frame["tokens"].to_numpy()`.
Repeating local signatures in every file makes them easy to get out of
sync. The callers also need to pass the original objects to Python and
know when an operation can copy a buffer.

## Guide

The [batch fit example](../examples/batch_fit) estimates the fixed cost
of running a batch and the extra time per token. Its `Goo.toml` brings
in two ordinary local dependencies.

```toml
[package]
name = "batch_fit"
version = "0.1.0"

[dependencies]
numpy = { path = "../../packages/numpy" }
polars = { path = "../../packages/polars" }
```

The [fit function](../examples/batch_fit/src/fit.goo) accepts a lazy
query. It selects the two numeric columns, removes invalid measurements
and collects once. NumPy fits an intercept and a slope. The
[caller](../examples/batch_fit/src/main.goo) can supply an in-memory
frame with `fit(batches.lazy())` or a file scan with
`fit(pl::scan_parquet("batches.parquet"))`.

With NumPy and Polars in the selected interpreter, run
`goo run examples/batch_fit -t python` from the repository root.

```text
overhead 0.250 s
per token 0.002 s
```

`series.to_numpy(false)` is rejected during checking. Write
`series.to_numpy(allow_copy: false)`. If a column with nulls needs
conversion, Polars can then raise an exception instead of copying.

## Rules

- The [NumPy package](../packages/numpy/src/arrays.goo) exports an
  `Array` view of `numpy.ndarray`. Its
  [linear solvers](../packages/numpy/src/linalg.goo) use that view.
  `lstsq` returns the coefficients, residuals, NumPy integer rank and
  singular values. Call `int(rank)` to use a Goo integer.
- The [Polars package](../packages/polars/src/frames.goo) depends on
  NumPy. A checked column read produces `Series`. Both `Series` and
  `DataFrame` return the same NumPy package's `Array` from `to_numpy`.
  A lazy operation returns a `LazyFrame` until `collect()`.
  An application that imports only NumPy needs no Polars installation.
- Use `use mod numpy::arrays as np;` and `use mod polars::frames as pl;`
  in each file that uses those aliases. Normal visibility, import and
  dependency rules apply. Neither package changes `python::numpy` or
  `python::polars` in other files. The Python modules built from the
  two packages are called `goo_numpy` and `goo_polars`.
- A view checks the original Python class, including subclasses. A
  method or attribute read checks the current result. A view carries
  no guarantee about array rank, element dtype, frame schema or
  contiguity. NumPy and Polars decide whether their operations allocate.
- A custom signature can leave the Python input type open, for example
  `fn select(self, _) -> Self;`. One selector can be a stored list, a
  live Python object or a literal. The checker enforces the declared
  argument count, typed positions and keyword-only options. Python
  handles the selector itself. See [RFC 0257](0257-python-call-signatures.md).
- The selected signatures describe common forms. Single-key frame
  indexing expects a column name. Pass multiple projections as one
  list. Use the underlying Python class for a different calling form.
  Python exceptions retain their identity. Explicit `#try` can capture
  them in Goo.

## Alternatives and costs

File-local `#[pyi] impl` declarations are useful for one application.
They cannot carry a method signature through a dependency's result.
An external `.pyi` file can describe an entire library, but takes the
place of the installed module's type information in that search path.
Named views let two applications choose different contracts. Each
checked result costs a runtime check. An obsolete signature can fail
when a library changes its return type.

## Compatibility

Both packages require CPython. Bytecode and native extensions use the
same classes. WebAssembly rejects programs importing these packages.
The existing [direct-import example](../examples/numpy_polars.goo)
remains independent. The compiler has no NumPy or Polars special cases.

## Verification

Run `goo test` on `packages/numpy`, `packages/polars` and
`examples/batch_fit` with `-t python` and `-t native`. The
[CLI tests](../tests/cli/numpy_polars.rs) check the dependency graph
with no interpreter, invalid arguments, inferred results and generated
Python types. The optional [Python comparisons](../tests/fixtures/numpy_polars_bindings.py)
exercise real libraries with type discovery enabled and disabled.

## Open questions

Future bindings can cover additional call forms as applications need
them. A typed array shape or frame schema would need a separate design.

## Decision and evidence

Implemented with ordinary package dependencies and checked Python
objects. The shared `Array` view makes an array returned by Polars
immediately usable in NumPy calls across a package boundary.

The [consumer tests](../tests/fixtures/numpy_polars_bindings.goo)
confirmed inferred results for all five views. Bytecode and native
extensions passed on CPython 3.12, 3.13 and 3.14 with NumPy 1.26.4,
2.3.5 and 2.5.5 and Polars 1.44.2, 2.0.0 and 2.2.0 respectively.
The Python comparisons checked shared buffers, subclass dispatch,
exceptions, a Parquet round trip and the fitted coefficients against
direct library calls.
