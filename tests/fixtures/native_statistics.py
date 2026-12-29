"""Compare native Rust bindings with the Python front ends of both libraries."""

import gc
from pathlib import Path
import sys
import weakref

import numpy as np
import polars as pl

sys.path.insert(0, ".")
import goo_native_numpy as products
import goo_native_polars as stats


def fails(kind, text, call, *args):
  try:
    call(*args)
  except kind as exc:
    assert text in str(exc), exc
    return
  raise AssertionError(f"{call} accepted invalid arguments")


for module in (products, stats):
  assert Path(module.__file__).samefile(module.__name__ + ".so")

# Direct C API calls must still work if Python-level dispatch is unavailable.
class Direct(np.ndarray):
  def __array_function__(self, *args, **kwargs):
    raise AssertionError("unexpected __array_function__ dispatch")

  def dot(self, *args, **kwargs):
    raise AssertionError("unexpected method call")


for x in [np.empty(0), np.arange(24.0)[::-2], np.broadcast_to(3.0, (7,))]:
  expected = np.dot(x, x)
  x = x.view(Direct)
  x.flags.writeable = False
  before = sys.getrefcount(x)
  for _ in range(40):
    assert products.dot(x, x) == expected
  assert sys.getrefcount(x) == before

for a in [np.empty((2, 0)), np.arange(48.0).reshape(6, 8)[::-1, ::2]]:
  expected = np.dot(a, a.T)
  actual = products.matmul(a.view(Direct), a.T.view(Direct))
  np.testing.assert_array_equal(np.asarray(actual), expected)
  reference = weakref.ref(actual)
  del actual
  gc.collect()
  assert reference() is None

x = np.ones(4)
fails(TypeError, "a must be a 1D", products.dot, x.reshape(2, 2), x)
for dtype in ["float32", "int64", np.dtype("f8").newbyteorder("S")]:
  fails(TypeError, "b must be a 1D", products.dot, x, x.astype(dtype))
fails(TypeError, "a must be a 2D", products.matmul, x, x)
fails(ValueError, "", products.dot, x, x[:2])
fails(ValueError, "", products.matmul, np.ones((3, 2)), np.ones((3, 2)))
assert products.dot(x, x) == 4.0

for data in [[-2**31, 2**31 - 1], [-5, 3, -1], [1], [1, 1, 3, 5]]:
  assert stats.median(data) == pl.Series(data, dtype=pl.Int32).median()
for tokens, millis in [
  ([0, 16, -1, 2, 10, 8], [100, 250, 5, 0, -5, 500]),
  ([2**31 - 1, 1], [1, 2**31 - 1]),
]:
  frame = pl.DataFrame({"tokens": tokens, "millis": millis})
  expected = frame.filter(pl.col("tokens") >= 0, pl.col("millis") > 0).select(
    (pl.col("tokens") * 1000.0 / pl.col("millis")).median()
  ).item()
  assert stats.median_rate(tokens, millis) == expected
fails(ValueError, "no valid rows", stats.median, [])
fails(ValueError, "no valid rows", stats.median_rate, [-1, 1], [5, 0])
fails(ValueError, "different lengths", stats.median_rate, [1], [])
