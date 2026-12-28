"""One source file for both interpreters. Expectations use Python and math."""

import math
from pathlib import Path

# Exercise reverse import order as well as the usual NumPy-first clients.
import polars as pl
import numpy as np
from numpy.linalg import LinAlgError, lstsq, solve
from numpy.testing import assert_allclose
from polars.testing import assert_frame_equal


def raises(error, call):
  try:
    call()
  except error:
    return
  raise AssertionError(f"expected {error.__name__}")


values = np.arange(24, dtype=np.int32).reshape(4, 6)
evens, odds = values[:, ::2], values[:, 1::2]
assert not np.shares_memory(evens, odds)
assert np.shares_memory(evens.reshape(-1), values)
assert not np.shares_memory(evens.ravel(), values)
values[::-1] = values
assert values[0].tolist() == list(range(18, 24))
evens[1:3] = [6, 5, 4]
assert values[1].tolist() == [6, 13, 5, 15, 4, 17]
assert values.strides == (24, 4)
assert values.T.flags.f_contiguous
assert np.asarray(values) is values
assert np.asarray(values, dtype=np.float64).dtype == np.float64
raises(ValueError, lambda: np.asarray(values, dtype=np.float32, copy=False))
raises(ValueError, lambda: np.array([[1], [1, 2]]))
raises(ValueError, lambda: np.ones((2, 3)) + np.zeros(4))
raises(IndexError, lambda: evens[4, 0])
raises(TypeError, np.arange)
raises(TypeError, lambda: np.ones(1).reshape())
assert np.arange(stop=3).tolist() == [0, 1, 2]


class Subclass(np.ndarray):
  pass


special = values.view(Subclass)
base = np.asarray(special)
assert type(base) is np.ndarray and np.shares_memory(special, base)
assert np.interp(-5., [1, 2], [10, 20], left=-1.) == -1.
assert np.interp([0., 3.], [1, 2], [10, 20], right=5.).tolist() == [10., 5.]

grid = np.arange(12).reshape((4, 3))
flags = np.array([True, False, True, False])
chosen = grid[flags]
assert flags.dtype == np.bool_ and flags[0] and not flags[1]
assert chosen.tolist() == [[0, 1, 2], [6, 7, 8]]
assert not np.shares_memory(chosen, grid)
assert grid[..., 0, None].shape == (4, 1)
assert grid[np.newaxis, ...].shape == (1, 4, 3)
assert np.shares_memory(grid, grid[None])
assert np.all(grid[:, 0, None] == grid[:, :1])
middle = (grid >= 3) & (grid < 9)
assert middle.all(axis=1).tolist() == [False, True, True, False]
assert middle.any() and (~middle).any() and not middle.all()
assert middle.sum() == 6 and middle.mean() == 0.5
assert grid[middle].tolist() == list(range(3, 9))
assert grid[~middle].tolist() == [0, 1, 2, 9, 10, 11]
assert grid[grid[:, 0] >= 9].tolist() == [[9, 10, 11]]
grid[middle] = -1
assert np.all(grid[grid < 0] == -1)
grid[flags] = grid[1::-1].copy()
assert grid[2, :].tolist() == [0, 1, 2]
assert np.isfinite(grid).all() and not np.isnan(grid).any()
assert np.array_equal(np.isinf([0., math.inf, math.nan]), [False, True, False])
raises(ValueError, lambda: bool(grid))
raises(IndexError, lambda: grid[np.array([True])])
raises(ValueError, lambda: grid.__setitem__(flags, np.ones(4)))
assert grid.tolist()[2] == [0, 1, 2]
flags_series = pl.Series("active", flags)
assert flags_series.dtype == pl.Boolean
assert flags_series.to_numpy().tolist() == flags.tolist()
raises(RuntimeError, lambda: flags_series.to_numpy(allow_copy=False))

x = np.linspace(-2, 2, 5)
assert x.tolist() == [-2., -1., 0., 1., 2.]
design = np.column_stack([np.ones(len(x)), x])
targets = np.stack([3 + 4 * x, 8 - x], axis=1)
weights, residuals, rank, singular = lstsq(design, targets, rcond=None)
assert weights.shape == (2, 2) and int(rank) == 2
assert residuals.shape == (2,) and max(residuals.tolist()) < 1e-22
assert singular[0] > singular[1] > 0
for row, expected in zip(weights.tolist(), [[3, 8], [4, -1]], strict=True):
  assert all(math.isclose(a, b, abs_tol=1e-12) for a, b in zip(row, expected, strict=True))
assert np.allclose(design @ weights, targets)
assert math.isclose(float(np.mean(np.square(x))), 2.)
assert np.array_equal((design.T @ design), np.array([[5., 0.], [0., 10.]]))
raises(LinAlgError, lambda: solve([[1., 1.], [2., 2.]], [1., 2.]))
raises(AssertionError, lambda: assert_allclose([1, 2], [1, 3]))

before = np.geterr()
with np.errstate(over="ignore", invalid="ignore"):
  saved = np.geterr()
  try:
    with np.errstate(over="raise", divide="raise", invalid="raise"):
      raises(FloatingPointError, lambda: np.sqrt([-1.0]))
      raises(FloatingPointError, lambda: np.array([1.]) / 0.)
      np.multiply([1e300], 1e100)
  except FloatingPointError:
    pass
  else:
    raise AssertionError("overflow did not propagate")
  assert np.geterr() == saved
assert np.geterr() == before

batches = pl.DataFrame({
  "job": ["a", "a", "b", "c", "a"],
  "seconds": [1., 2., 3., None, 0.],
  "tokens": [6, 18, 24, 8, 0],
})
labels = pl.DataFrame({"job": ["a", "b"], "label": ["vit", "λ"]})
valid = pl.col("seconds").is_finite() & (pl.col("seconds") > 0)
speed = (pl.col("tokens") / pl.col("seconds")).alias("speed")
plan = (
  batches.lazy().filter(valid)
    .join(labels.lazy(), on="job")
    .with_columns(speed)
    .group_by("label")
    .agg(pl.col("speed").mean(), pl.len().alias("n"))
    .sort("label")
)
report = plan.collect(engine="streaming")
assert report.rows() == [("vit", 7.5, 2), ("λ", 8., 1)]
assert report.equals(plan.collect())
assert report.to_dict(as_series=False)["n"] == [2, 1]
raises(AssertionError, lambda: assert_frame_equal(report, report.head(1)))
# A batch error belongs to the failing collection. Other plans still work.
class BadBatch(ValueError):
  pass


def reject(batch):
  raise BadBatch("invalid data")


bad = batches.lazy().select(pl.col("tokens").map_batches(
  reject, return_dtype=pl.Int64, is_elementwise=True,
))
raises(BadBatch, bad.collect)
assert pl.collect_all([plan])[0].equals(report)
# Streaming is free to return several chunks even for a small report.
assert report["n"].to_numpy().dtype == np.uint32
assert pl.Series([2, 1], dtype=pl.UInt32).to_numpy(allow_copy=False).dtype == np.uint32
assert pl.Series([None, 1], dtype=pl.UInt8).to_numpy().dtype == np.float32
assert pl.DataFrame(schema=["x", "y"]).shape == (0, 2)
table = pl.DataFrame({"a": [1], "b": [2]}, schema=["b", "a"])
assert table.row(0) == (2, 1)
assert pl.DataFrame([table["a"], table["b"]], schema=["b", "a"]).row(0) == (1, 2)
series = batches["tokens"]
shared = series.to_numpy(allow_copy=False)
assert isinstance(shared, np.ndarray) and not shared.flags.writeable
assert np.shares_memory(shared, batches["tokens"].to_numpy(allow_copy=False))
raises(ValueError, lambda: shared.__setitem__(0, 10))
raises(RuntimeError, lambda: series.to_numpy(writable=True, allow_copy=False))
raises(RuntimeError, lambda: batches["seconds"].to_numpy(allow_copy=False))
assert math.isnan(float(batches["seconds"].to_numpy()[3]))
copy = series.to_numpy(writable=True)
copy[0] = 99
assert series[0] == 6
split = pl.concat([batches[:2], batches[2:]], rechunk=False)
raises(RuntimeError, lambda: split["tokens"].to_numpy(allow_copy=False))
assert_frame_equal(split, batches)

# The driver swaps this directory between actual implementations.
# Reading precedes writing, so each reader must accept the other's file.
source = Path("incoming.parquet")
if source.exists():
  assert_frame_equal(pl.read_parquet(source), batches)
  scan = pl.scan_parquet(source).filter(valid).select("tokens")
  assert scan.collect()["tokens"].to_list() == [6, 18, 24]
batches.write_parquet("outgoing.parquet")
assert_frame_equal(pl.read_parquet("outgoing.parquet"), batches)
print(report.rows())
