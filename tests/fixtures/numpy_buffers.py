"""Compare CPU buffer kernels and NumPy on arrays with explicit storage."""

import importlib.util
import sys

import numpy as np


spec = importlib.util.spec_from_file_location("train_ops", sys.argv[1])
ops = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ops)


def reject(kind, fn, *args, out):
  before = out.tobytes()
  try:
    fn(*args, out=out)
  except kind:
    assert out.tobytes() == before
    return
  raise AssertionError((fn, kind))


for dtype in (np.float16, np.float32, np.float64):
  accumulator = np.float32 if dtype == np.float16 else dtype
  for shape in [(), (0,), (3, 0), (0, 7), (2, 0, 1), (7,), (3, 17), (2, 3, 33), (2, 4, 1025)]:
    n = int(np.prod(shape))
    # Build a contiguous view with a nonzero byte offset. Small binary
    # fractions give exact sums even for widths spanning several blocks.
    values = np.arange(n + 1, dtype=np.int32) % 21 - 10
    a = (values.astype(dtype) / dtype(8))[1:].reshape(shape)
    a.flags.writeable = False
    out = np.full(shape, 42, dtype=dtype)
    assert ops.clipped_step(a, a, 0.25, out=out) is out
    expected = a - 0.25 * np.clip(a, -1, 1)
    np.testing.assert_array_equal(out, expected)
    assert ops.squared_relu(a, out=out) is out
    np.testing.assert_array_equal(out, np.maximum(a, 0) ** 2)
    if not shape:
      reject(ValueError, ops.sum_squares, a, out=out)
      continue
    reduced = np.full(shape[:-1], np.nan, dtype=accumulator)
    assert ops.sum_squares(a, out=reduced) is reduced
    expected = (a.astype(accumulator) ** 2).sum(axis=-1, dtype=accumulator)
    np.testing.assert_array_equal(reduced, expected)
    if not shape[-1]:
      assert not np.signbit(reduced).any()
    if accumulator != dtype:
      reject(TypeError, ops.sum_squares, a, out=np.empty(shape[:-1], dtype=dtype))
  x = np.arange(12, dtype=dtype).reshape(3, 4)
  y = np.full_like(x, -1)
  reject((BufferError, ValueError), ops.clip_gradient, x.T, out=y)
  reject((BufferError, ValueError), ops.clip_gradient, x[::-1], out=y)
  reject((BufferError, ValueError), ops.clip_gradient, x, out=y[:, ::-1])
  reject(TypeError, ops.clip_gradient, x.astype(x.dtype.newbyteorder(">")), out=y)
  reject(TypeError, ops.clip_gradient, x, out=y.astype(y.dtype.newbyteorder(">")))
  reject(ValueError, ops.sum_squares, x, out=np.empty((3, 1), dtype=accumulator))
  reject(ValueError, ops.clip_gradient, x, out=y.reshape(2, 6))
  unaligned = np.ndarray(x.shape, dtype=dtype, buffer=bytearray(x.nbytes + 1), offset=1)
  reject(ValueError, ops.clip_gradient, unaligned, out=y)
  y.flags.writeable = False
  reject((ValueError, BufferError), ops.clip_gradient, x, out=y)


assert "torch" not in sys.modules
print("NumPy binary16, binary32 and binary64 kernels passed")
