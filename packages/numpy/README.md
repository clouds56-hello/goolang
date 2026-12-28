# NumPy bindings

Add `numpy = { path = "../../packages/numpy" }` under `[dependencies]`
for a package in `examples/`. Import `use mod numpy::arrays as np;`
and optionally `use mod numpy::linalg;`. The selected CPython
environment needs NumPy. Run `goo test packages/numpy -t python`
from the repository root.

For a native executable without Python, use the
[standalone packages](../standalone/README.md).

| Operation | Behavior |
| --- | --- |
| `value$np::Array` | Check for `numpy.ndarray` or a subclass and keep the object. |
| `np::asarray(data)` | Ask NumPy to convert the input. A compatible base array can be returned unchanged. |
| `np::array(data)` | Construct an array with NumPy's default copy behavior. |
| `np::arange(stop)`, `np::ones(shape)`, `np::zeros(shape)` | Create arrays. Use `dtype: "float32"` with `array`, `asarray`, `ones` or `zeros` to choose a dtype. |
| `np::column_stack([x, y])`, `np::stack([x, y])`, `np::concatenate([x, y])` | Combine checked arrays. The last two accept `axis`. |
| `np::sqrt(a)` | Take the elementwise square root of a vector or matrix. |
| `linalg::solve(a, b)` | Solve a square linear system. |
| `linalg::lstsq(a, b)` | Return the coefficients, residuals, NumPy integer rank and singular values. The default `rcond` is `None`. |

The [array view](src/arrays.goo) also types `shape`, `size`, `ndim`,
`dtype`, `T`, `copy`, `ravel`, `reshape` and `astype`. For example,
`np::arange(6).reshape((2, 3))` gives an `np::Array`. A failed reshape
raises NumPy's own exception. See the [solver bindings](src/linalg.goo)
and [training example](../../examples/batch_fit/src/fit.goo).
