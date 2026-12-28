# Polars bindings

Use `use mod polars::frames as pl;` with the
[local dependencies](../../docs/python.md#use-the-numpy-and-polars-bindings).
The selected CPython environment needs Polars and NumPy. Run
`goo test packages/polars -t python` from the repository root.

For a native executable without Python, use the
[standalone packages](../standalone/README.md).

| Operation | Result |
| --- | --- |
| `pl::frame(data)`, `pl::read_parquet(path)` | A `DataFrame`. For rows, supply `schema` and `orient: "row"` to `frame`. |
| `pl::series(name, values)`, `frame["name"]`, `frame.get_column("name")` | A `Series` with checked `name`, `len()` and `null_count()`. |
| `pl::col("name")` | An `Expr` for projections, aliases, filters and aggregations. |
| `frame.lazy()`, `pl::scan_parquet(path)` | A `LazyFrame`. Call `collect()` to execute the query. |
| `series.to_numpy()`, `frame.to_numpy()` | The [NumPy package's array view](../numpy/README.md). Set `allow_copy: false` to require a shared buffer. |

Both frame views support `head`, `select`, `filter`, `with_columns`
and `sort`. Give `filter` one expression. Give `select` or
`with_columns` a single argument, using a list for several columns.
For example, `frame.lazy().select(["a", "b"]).collect()` checks each
result and keeps execution lazy until collection.

The [signatures](src/frames.goo) cover a subset of Polars. To select
rows by integer index, first assign the view to the underlying
`python::polars` class as shown in the [guide](../../docs/python.md#use-the-numpy-and-polars-bindings).
