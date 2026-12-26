"""Check the public report functions on real columnar and strided inputs."""

import math
import sys

import numpy as np
import polars as pl
from polars.testing import assert_frame_equal

sys.path.insert(0, ".")
from numpy_polars import rank_by_distance, throughput

data = pl.DataFrame({
  "model": ["a", "a", "a", "b", "b", "b", "b", "b"],
  "tokens": [None, 0.0, 9.0, -2.0, math.nan, math.inf, 4.0, 2.0],
  "seconds": [1.0, 1.0, 3.0, 1.0, 1.0, 1.0, None, 0.5],
})
fragmented = pl.concat([data[:2], data[2:]], rechunk=False)
assert throughput(fragmented).rows() == [("a", 2, 1.5), ("b", 1, 4.0)]
assert throughput(data.clear()).is_empty()
assert_frame_equal(fragmented, data)

huge = pl.DataFrame({
  "model": ["a", "a"],
  "tokens": [1e300, 4.0],
  "seconds": [1e-100, 0.5],
})
with np.errstate(over="ignore"):
  assert throughput(huge).rows() == [("a", 1, 8.0)]
with np.errstate(over="raise"):
  try:
    throughput(huge)
  except FloatingPointError:
    pass
  else:
    raise AssertionError("ignored the caller's NumPy error policy")

points = pl.DataFrame({
  "name": ["far", "near", "origin"],
  "x": [3e200, 3e-200, 0.0],
  "y": [4e200, 4e-200, 0.0],
})
query = np.array([0.0, 9.0, 0.0, 9.0])[::2]
query.flags.writeable = False
with np.errstate(over="raise", invalid="raise"):
  ranked = rank_by_distance(points, query)
assert ranked["name"].to_list() == ["origin", "near", "far"]
np.testing.assert_allclose(ranked["distance"].to_numpy(), [0.0, 5e-200, 5e200], atol=0)
assert rank_by_distance(points.clear(), query).is_empty()
assert points.columns == ["name", "x", "y"]

# Several incompatible shapes would otherwise broadcast without an error.
for shape in [(), (0,), (1,), (3,), (1, 2), (3, 2), (2, 1)]:
  try:
    rank_by_distance(points, np.zeros(shape))
  except ValueError as error:
    assert "expected a query with shape (2,)" in str(error)
  else:
    raise AssertionError(f"accepted a query with shape {shape}")
assert_frame_equal(rank_by_distance(points, query), ranked)

# Converting either column to float64 before subtracting loses these offsets.
base = 2 ** 63
large = pl.DataFrame({
  "name": ["far", "near"],
  "x": pl.Series([base + 3, base], dtype=pl.UInt64),
  "y": pl.Series([base - 4, base - 1], dtype=pl.Int64),
})
origin = np.array([base, base], dtype=np.uint64)
assert rank_by_distance(large, origin).rows() == [("near", 1.0), ("far", 5.0)]
