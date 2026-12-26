"""Run the calibration guide with an eager frame and a deferred Parquet scan."""

import gc
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

import numpy as np
import polars as pl
from polars.testing import assert_frame_equal

sys.path.insert(0, ".")
from calibration import calibrate

knots = np.array([-2.0, 0.0, 2.0])
levels = np.array([0.1, -1.0, 0.5, -1.0, 0.9])[::2]
data = pl.DataFrame({
  "model": ["tiny", "base", "tiny", "tiny", "base", "base", "tiny"],
  "score": [0.0, -1.0, 2.5, None, 1.5, float("nan"), -3.0],
})
with TemporaryDirectory() as directory:
  path = Path(directory) / "scores.parquet"
  data.write_parquet(path)
  plans = [calibrate(frame, knots, levels) for frame in (data, pl.scan_parquet(path))]
  assert all(isinstance(plan, pl.LazyFrame) for plan in plans)

  # The callback sees the edit and retains the strided view through collection.
  levels[1] = 0.45
  values = np.interp(data["score"].to_numpy(), knots, levels)
  expected = data.with_columns(pl.Series("confidence", values, nan_to_null=True))
  empty = calibrate(data.clear(), knots, levels)
  del knots, levels
  gc.collect()
  for engine in ["auto", "streaming"]:
    for result in pl.collect_all(plans, engine=engine):
      assert_frame_equal(result, expected)
  assert_frame_equal(empty.collect(), expected.clear())
  assert "confidence" not in data.columns

  bad = calibrate(data, np.array([1.0, 2.0]), np.array([0.5]))
  try:
    bad.collect()
  except ValueError as error:
    assert "length" in str(error)
  else:
    raise AssertionError("different knot and level counts passed")
  assert_frame_equal(plans[0].collect(), expected)
