# Standalone arrays and data frames

Run a Goo program without CPython, or run an existing Python client
against local modules built from the same Rust source. This is an
experimental subset of the NumPy and Polars APIs. The regular
[NumPy](../numpy/README.md) and [Polars](../polars/README.md)
bindings remain available for installed libraries.

## Run Goo first

Use a recent stable Rust toolchain and a
[supported Linux native host](../../docs/native.md#call-rust-or-c-from-goo).
From the repository root with `goo` on `PATH`, run the following.

```sh
goo check examples/model_neighbors -t native
cargo build --locked --release --manifest-path packages/standalone/Cargo.toml
goo run examples/model_neighbors -t native
```

```text
medium 0.50
small 1.00
```

The [example](../../examples/model_neighbors/src/main.goo) filters
incomplete measurements, scales two columns by different amounts,
computes distances and returns the two closest models. It takes
`pl::DataFrame` and `np::Array` as inputs. The ranking code lives
entirely in the application.

The check needs only the Goo sources. The default Cargo build creates
`packages/standalone/target/release/libgoo_science.a`. It builds Rust
Polars with lazy queries and Parquet, so the first build can take a
while. Set `--target-dir packages/standalone/target` if Cargo would
put the output elsewhere. Rebuild after changing the Rust sources.

## Switch an existing application

In [examples/batch_fit/Goo.toml](../../examples/batch_fit/Goo.toml)
change only the two dependency paths. Keep the local names.

```toml
[dependencies]
numpy = { path = "../../packages/standalone/numpy" }
polars = { path = "../../packages/standalone/polars" }
```

```sh
goo test examples/batch_fit -t native
goo run examples/batch_fit -t native
```

```text
overhead 0.250 s
per token 0.002 s
```

The [fit](../../examples/batch_fit/src/fit.goo) still uses
`numpy::arrays`, `numpy::linalg::lstsq` and `polars::frames`. For the
[Python version](../../docs/python.md#use-the-numpy-and-polars-bindings)
choose `../../packages/numpy` and `../../packages/polars` together.
The [swap test](../../tests/cli/standalone.rs) does this in a temporary
directory and leaves the checkout unchanged.

### Storage, dtypes and results

| Operation | Behavior in standalone Goo |
| --- | --- |
| [Construct an array](numpy/src/arrays.goo) | `array` makes independent storage. `asarray` can reuse an existing array. Use numeric vectors, rectangular nested lists or the constructors `arange`, `linspace`, `eye`, `full`, `zeros` and `ones`. |
| Read or write | `a[1, 2]` reads a `float`. Use `a.integer((1, 2))` for an exact `int` from integral storage. `a[1, 2] = 8` changes writable storage. `shape` and byte `strides` are lists of `i32`. |
| Change layout | `a.T`, `a.row(i)` and `a.slice(step: -1)` are views. `reshape`, `ravel` and `astype` can copy. Check overlap with `np::shares_memory`. |
| Compute | Arithmetic broadcasts over trailing dimensions. `sum`, `mean`, `min` and `max` return `float` for a whole array and an array for an explicit axis. Use `dot` for two vectors, `matmul` for vector or matrix products and `interp` for one-dimensional linear interpolation. |
| [Solve](numpy/src/linalg.goo) | `solve` handles square matrices. `lstsq` returns coefficients, residuals, `i32` rank and singular values. Both accept one or several targets. |
| [Build a frame](polars/src/frames.goo) | Use `pl::frame({"name": ["a", "b"], "x": [2, None]})`, a list of Series, or two- or three-field tuples with `orient: "row"`. For a stored dictionary, declare `dict<str, pl::Values>`. |
| Query | Use `select`, `filter`, `with_columns`, `sort`, `join` and `group_by(...).agg(...)` on frames or plans. `scan_parquet` and `lazy` defer work until `collect`. Use `read_parquet` for an eager read and `write_parquet` to save a frame. |
| Read a column | `frame["x"]` is a Series. `frame["x"][i]` is a scalar. Check `.is_null()` before `int`, `float` or `str` conversion. `row` and `rows` return Goo lists. |

Arrays store `bool`, `uint8`, `uint32`, `uint64`, `int32`, `int64`, `float32` or
`float64`. Rank is limited to 64. Dimensions, total element count
and Goo indices must fit `i32`. Use `np::zeros(0)` or a typed list
for empty inputs. Integer bounds in `arange` are checked. The
[solver](src/linalg.rs) uses [faer](https://docs.rs/faer/0.24.4/faer/)
and finite real inputs. It works internally in double precision.
The least-squares tests cover rank deficiency, underdetermined
systems and the [residual shape rules](https://numpy.org/doc/stable/reference/generated/numpy.linalg.lstsq.html).

### Filter with a boolean mask

A boolean vector can select rows. A mask with the same shape as the
array gathers individual elements into a vector. A selection has its
own storage. Assigning through the mask updates the destination.

```rust
let a = np::arange(6).reshape((2, 3));
let selected = a.filter(np::array([false, true]));
let keep = (a >= 2).and_(a < 5);
let values = a.filter(keep);
a[keep] = 0;
assert(selected[0, 0] == 3.0 && values.sum() == 9.0);
assert(a.sum() == 6.0);
```

Use `np::equal(a, b)` for an elementwise equality mask, `.boolean(i)`
to read a boolean element, and `.any()` or `.all()` to test the mask.
In Python use `a[keep]` to select elements. Polars packs boolean
columns as bits. Converting those columns to byte-addressable boolean
arrays needs a copy.

### Share storage deliberately

```rust
let a = np::arange(6).reshape((2, 3));
let row = a.row(1);
row[1] = 20;
assert(a[1, 1] == 20.0);
let s = pl::series("counts", row);
let view = s.to_numpy(allow_copy: false);
row[1] = 30;
assert(view[1] == 20.0 && !view.writable);
```

The Rust [column conversion](src/table.rs) takes a typed snapshot of
the array in logical order. Importing a single dense, supported
numeric column with no nulls into an array shares its storage
read-only. The array keeps the column alive. A writable result,
separate columns, several chunks or converting missing values to NaN
can require a copy. Use a strict [copy policy](https://docs.pola.rs/api/python/stable/reference/series/api/polars.Series.to_numpy.html)
to reject that allocation. The failure is `ValueError` in Goo and
`RuntimeError` in Python. Calling `.copy()` gives independent storage.

## Try unchanged Python imports

The optional [PyO3 adapter](python/src/lib.rs) exposes two module
entry points in a single Linux shared object. Use a CPython 3.12,
3.13 or 3.14 interpreter. `GOO_PYTHON` defaults to `python3`.

```sh
PYO3_BUILD_EXTENSION_MODULE=1 PYO3_PYTHON="${GOO_PYTHON:-python3}" cargo build --locked --release --manifest-path packages/standalone/Cargo.toml --workspace
bun scripts/standalone_python.ts -c 'import numpy as np, polars as pl; print(pl.Series([3, 4]).to_numpy() @ np.ones(2))'
```

```text
7.0
```

Replace `-c '...'` with the path to a Python program. The
[launcher](../../scripts/standalone_python.ts) puts two links to the
binary in a private directory, sets `PYTHONPATH` for the child only,
runs Python with `-S -P`, then removes the links. That process can
use the standard library and the two modules. Site packages and the
script directory are excluded from automatic import search. Use the
[ordinary bindings](../../docs/python.md#use-numpy-and-polars)
when your project relies on other installed packages.

The adapters handle basic Python indexing, slicing, `@`, arithmetic,
reductions, `numpy.linalg`, common frame expressions and Parquet.
The [calibration guide](../../docs/python.md#calibrate-scores-in-a-lazy-polars-query)
also runs with these imports. `map_batches` requires a declared
`return_dtype` and a callable returning a Series. The callback can run
on a query worker at collection time. Its exceptions reach the caller.
`collect_all` collects plans in input order.
Python scalar results use built-in numbers. Dtype descriptors do
not reproduce NumPy's scalar class hierarchy. Floating-point error
policies cover common elementwise failures. The modules lack integer array indexing, mixed advanced
indices, complex and object arrays, many dtypes, many keyword options
and the NumPy C API. No wheel is installed. Native code compiled
against NumPy still needs a compatible NumPy installation. The
standalone Goo packages require the native target.

## Verify the swap

After both builds, run the library tests and the CLI integration
tests. The full comparison also needs [installed NumPy and Polars](../../docs/python.md#use-numpy-and-polars)
and matching Python development files for the native extension tests.

```sh
cargo test --locked --release --manifest-path packages/standalone/Cargo.toml
goo test packages/standalone/numpy -t native
goo test packages/standalone/polars -t native
GOO_TEST_NATIVE=1 cargo test --locked --test cli standalone:: -- --include-ignored
```

To test only the unchanged Goo programs without an interpreter, run
`cargo test --locked --test cli standalone::native_packages -- --ignored`
after the default build. The test checks executable dependencies with
`readelf`. The [Python comparison](../../tests/fixtures/standalone_science.py)
exercises numerical results, eager and lazy queries, errors, memory
sharing and file exchange. [RFC 0312](../../rfcs/0312-standalone-scientific-packages.md)
defines the package boundary.
