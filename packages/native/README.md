# Native NumPy and Polars bindings

These two Goo packages call Rust functions through the
[native binding ABI](../../rfcs/0310-native-bindings.md). Build their
static archives with Cargo. The workspace and lockfile here keep the
scientific dependencies out of the compiler build.

| Package | What runs | Required at run time |
| --- | --- | --- |
| [Polars](polars/src/stats.goo) | Rust `polars-core` computes medians on Goo columns | A compatible native host |
| [NumPy](numpy/src/products.goo) | Rust calls the NumPy array C API on live arrays | CPython with NumPy |

For complete Goo applications that construct arrays, fit models
and run queries without a Python host, see the
[standalone packages](../standalone/README.md).

## Run Polars without Python

From the repository root on [supported Linux hosts](../../docs/native.md#call-rust-or-c-from-goo),
build only the Polars archive and run its Goo tests.

```sh
cargo build --locked --release --manifest-path packages/native/Cargo.toml -p goo_native_polars
goo test packages/native/polars -t native
```

An application under `examples/` can add this dependency to `Goo.toml`.

```toml
[dependencies]
stats = { path = "../../packages/native/polars" }
```

```rust
use stats::{median, median_rate};

fn main() {
  println(median([-4, 1, 2, -2])!);
  println(median_rate([64, 128, 240], [500, 500, 1000])!);
}
```

```text
-0.5
240.0
```

Both operations return `Result<float, str>`. `median_rate` accepts
equal-length lists of token counts and elapsed milliseconds. It keeps
nonnegative counts and positive durations, then reports median tokens
per second. Empty results and mismatched lengths produce errors.

Goo passes each `[i32]` as a pointer and a count. The
[Rust implementation](polars/src/lib.rs) constructs Polars columns
from those slices. Polars allocates its own column storage. This path
takes Goo lists, and the existing [Python bindings](../polars/README.md)
work with Python `DataFrame` and `LazyFrame` objects.

## Use NumPy's C API

Select a CPython 3.12, 3.13 or 3.14 environment with NumPy and matching
[development headers](../../docs/native.md#host-python-in-a-native-executable).
Build both archives, then run the combined example.

```sh
PYO3_PYTHON="$GOO_PYTHON" cargo build --locked --release --manifest-path packages/native/Cargo.toml
goo test packages/native/numpy -t native
goo run examples/native_statistics -t native
```

```text
median 240.0 tokens/s
fitted 224.0 tokens/s
```

The [example](../../examples/native_statistics/src/main.goo) first
uses Rust Polars to give each batch equal weight. It then uses two
dot products to fit a line through the origin. That fit weights
each batch rate by the square of its duration.

Use [the example manifest](../../examples/native_statistics/Goo.toml)
for the three local dependencies. Import `use products::{dot, matmul};`
to accept the existing [NumPy `Array` view](../numpy/src/arrays.goo).
`dot` takes two vectors and returns `float`. `matmul` takes two
matrices and returns an `Array`. Both require native-endian `float64`
elements. Use `np::asarray(data, dtype: "float64")` when conversion
is intended. That conversion can allocate.

The [Rust adapter](numpy/src/lib.rs) uses PyO3 and `rust-numpy` to
call [`PyArray_MatrixProduct`](https://numpy.org/doc/stable/reference/c-api/array.html#c.PyArray_MatrixProduct).
It accepts strided and read-only arrays and passes their original
references. NumPy decides whether to allocate internal buffers.
Python `dot` method and `__array_function__` overrides do not select
the operation here. Use the ordinary Python API when those hooks matter.
Incorrect rank or dtype raises `TypeError`. Incompatible dimensions
raise NumPy's `ValueError`.

## Verify both bindings

With both Python libraries available for comparison, use the same
environment to run the [integration test](../../tests/fixtures/native_statistics.py).

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test cli native_bindings:: -- --include-ignored
cargo fmt --manifest-path packages/native/Cargo.toml --all --check
cargo clippy --locked --release --manifest-path packages/native/Cargo.toml --all-targets -- -D warnings
```

The manifests look for release archives in `packages/native/target/release`.
If Cargo uses a custom target directory, pass `--target-dir packages/native/target`
to the build command. Rebuild after changing the Rust source.
