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
