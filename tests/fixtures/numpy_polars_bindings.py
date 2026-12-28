"""Compare the Goo packages and their consumer with the installed libraries."""

from pathlib import Path
import sys
from tempfile import TemporaryDirectory

import numpy as np
import polars as pl
from polars.testing import assert_frame_equal

sys.path.insert(0, ".")
import batch_fit
import goo_numpy as arrays
import goo_polars as frames


def fails(kind, call, *args):
  try:
    call(*args)
  except kind as exc:
    return exc
  raise AssertionError(f"{call} accepted invalid arguments")


x = np.arange(24, dtype=np.float64).reshape(4, 6)[::-1, ::2]
x.flags.writeable = False
data = frames.frame({"tokens": [50, 150, 250], "seconds": [0.4, 1.1, 1.3]})
a, f = batch_fit.views(x, data)
assert a is x and f is data
assert arrays.asarray(x) is x
assert not np.shares_memory(arrays.array(x), x)
assert arrays.asarray(x, dtype="float32").dtype == np.float32
assert np.shares_memory(batch_fit.reshape(x), x)
np.testing.assert_array_equal(arrays.stack([x, x]), np.stack([x, x]))
np.testing.assert_array_equal(arrays.concatenate([x, x], axis=None), np.concatenate([x, x], axis=None))
fails(TypeError, batch_fit.reshape, [1, 2])
fails(TypeError, arrays.stack, [x, "bad array"])
fails(ValueError, arrays.stack, [x, x.T])

assert isinstance(frames.frame(), pl.DataFrame)
assert isinstance(frames.series("x", []), pl.Series)
assert isinstance(frames.col("x"), pl.Expr)
series, tokens = batch_fit.column(data)
assert isinstance(series, pl.Series)
assert not tokens.flags.writeable
assert np.shares_memory(tokens, data["tokens"].to_numpy(allow_copy=False))
nullable = frames.frame({"tokens": [5, None, 2]})
fails(RuntimeError, batch_fit.column, nullable)
expected = nullable.filter(pl.col("tokens").is_not_null()).with_columns(
  pl.col("tokens").alias("count"),
).sort("count", descending=True)
assert_frame_equal(batch_fit.ordered(nullable), expected)

# Fit a full-rank system and keep NumPy's scalar and array types.
design = np.column_stack((np.ones(len(tokens)), tokens))
seconds = data["seconds"].to_numpy()
reference = np.linalg.lstsq(design, seconds, rcond=None)
solution = arrays.lstsq(design, seconds)
assert type(solution[2]) is type(reference[2])
for actual, expected in zip(solution, reference, strict=True):
  np.testing.assert_allclose(actual, expected)
np.testing.assert_allclose(batch_fit.fit(data.lazy()), reference[0])
with TemporaryDirectory() as tmp:
  path = str(Path(tmp) / "batches.parquet")
  restored, weights = batch_fit.from_file(data, path)
  assert_frame_equal(restored, data)
  np.testing.assert_allclose(weights, reference[0])
  np.testing.assert_allclose(batch_fit.fit(pl.scan_parquet(path)), weights)

fails(TypeError, batch_fit.fit, data)
fails(pl.exceptions.ColumnNotFoundError, batch_fit.fit, nullable.lazy())
assert "two valid batches" in str(fails(ValueError, batch_fit.fit, data.head(1).lazy()))
constant = data.with_columns(pl.lit(3).alias("tokens"))
assert "both coefficients" in str(fails(ValueError, batch_fit.fit, constant.lazy()))


# A view must keep subclass dispatch and check the result of each call.
class Switched(np.ndarray):
  def reshape(self, shape):
    assert shape == self.shape
    if isinstance(self.answer, Exception):
      raise self.answer
    return self.answer


special = x.view(Switched)
special.answer = x
assert batch_fit.reshape(special) is x
special.answer = "wrong"
fails(TypeError, batch_fit.reshape, special)
special.answer = LookupError("reshape")
assert fails(LookupError, batch_fit.reshape, special) is special.answer
