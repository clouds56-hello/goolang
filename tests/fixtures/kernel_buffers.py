"""Exercise the CPU buffer interface without a tensor library."""

from array import array
import ctypes
import gc
import importlib.util
import math
import sys
import weakref


spec = importlib.util.spec_from_file_location("train_ops", sys.argv[1])
ops = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ops)


def fails(kind, fn, *args, **kwargs):
  try:
    fn(*args, **kwargs)
  except kind as error:
    return error
  raise AssertionError((kind, fn))


def shaped(values, *shape):
  return memoryview(values).cast("B").cast(values.typecode, list(shape))


# ctypes supplies an explicit byte-order prefix for both layouts.
for kind in (ctypes.c_float, ctypes.c_double):
  swapped = kind.__ctype_be__ if sys.byteorder == "little" else kind.__ctype_le__
  values = (kind * 3)(-2, 0.5, 3)
  out = (kind * 3)()
  assert ops.clip_gradient(values, out=out) is out
  assert list(out) == [-1, 0.5, 1]
  foreign = (swapped * 3)(4, 5, 6)
  fails(TypeError, ops.clip_gradient, foreign, out=out)
  fails(TypeError, ops.clip_gradient, values, out=foreign)
  assert list(foreign) == [4, 5, 6]


for kind in ("f", "d"):
  a = array(kind, [-2, -1, 0, 1, 2, 3])
  b = array(kind, [0.5] * 6)
  dst = array(kind, [100] * 6)
  readonly = memoryview(a).toreadonly()
  assert ops.clipped_step(readonly, b, 2, out=dst) is dst
  assert dst.tolist() == [-3, -2, -1, 0, 1, 2]
  assert ops.scaled_add(1.5, a, 0.5, out=dst) is dst
  assert dst.tolist() == [0.5, 1, 1.5, 2, 2.5, 3]
  assert ops.scaled_add(a, a, 1, out=dst) is dst
  assert dst.tolist() == [-4, -2, 0, 2, 4, 6]
  assert ops.squared_relu(a, out=dst) is dst
  assert dst.tolist() == [0, 0, 0, 1, 4, 9]
  assert a.tolist() == [-2, -1, 0, 1, 2, 3] and b.tolist() == [0.5] * 6
  matrix = shaped(a, 2, 3)
  target = shaped(dst, 2, 3)
  assert ops.clip_gradient(matrix, out=target) is target
  assert target.tolist() == [[-1, -1, 0], [1, 1, 1]]
  reduced = array(kind, [0, 0])
  assert ops.sum_squares(matrix, out=reduced) is reduced
  assert reduced.tolist() == [5, 14]
  scalar = shaped(array(kind, [-1]))
  assert ops.sum_squares(a, out=scalar) is scalar
  assert scalar[()] == 19
  assert ops.clip_gradient(scalar, out=shaped(b[:1]))[()] == 1
  fails(ValueError, ops.sum_squares, scalar, out=scalar)
  fails(ValueError, ops.sum_squares, a, out=array(kind, [0]))
  empty = array(kind)
  assert ops.squared_relu(empty, out=empty) is empty
  ops.sum_squares(empty, out=scalar)
  assert scalar[()] == 0 and math.copysign(1, scalar[()]) == 1
  slab = array(kind, [-2, 1, 4, 0, 0, 0])
  view = memoryview(slab)
  assert ops.clip_gradient(view[:3], out=view[3:]).obj is slab
  assert slab.tolist() == [-2, 1, 4, -1, 1, 1]
  before = slab.tobytes()
  for source, output in [(view[:3], view[1:4]), (view[1:4], view[:3]), (slab, slab)]:
    fails(ValueError, ops.clip_gradient, source, out=output)
  fails(ValueError, ops.scaled_add, a, slab, 2, out=slab)
  assert slab.tobytes() == before
  before = dst.tobytes()
  fails(ValueError, ops.scaled_add, a, matrix, 1, out=dst)
  fails(ValueError, ops.clip_gradient, matrix, out=dst)
  fails(ValueError, ops.clip_gradient, a[:1], out=dst)
  fails(BufferError, ops.clip_gradient, a, out=readonly)
  fails(BufferError, ops.clip_gradient, readonly[::2], out=dst)
  fails(BufferError, ops.clip_gradient, a[:3], out=memoryview(dst)[::2])
  fails(TypeError, ops.clip_gradient, array("i", [1] * 6), out=dst)
  fails(TypeError, ops.clip_gradient, b"abc", out=dst)
  fails(TypeError, ops.clip_gradient, 2, out=dst)
  fails(TypeError, ops.clip_gradient, a, out=None)
  fails(TypeError, ops.clip_gradient, a, dst)
  fails(TypeError, ops.clip_gradient, x=a, out=dst)
  fails(TypeError, ops.clip_gradient, a, output=dst)
  fails(TypeError, ops.clip_gradient, a, out=dst, scale=2)
  fails(TypeError, ops.scaled_add, a, 2, True, out=dst)
  fails(OverflowError, ops.scaled_add, a, 2, 1 << 2048, out=dst)
  other = array("d" if kind == "f" else "f", a)
  fails(TypeError, ops.scaled_add, a, other, 1, out=dst)
  fails(TypeError, ops.clip_gradient, other, out=dst)
  raw = bytearray(1 + 6 * a.itemsize)
  unaligned = memoryview(raw)[1:].cast(kind)
  fails(ValueError, ops.clip_gradient, unaligned, out=dst)
  fails(ValueError, ops.clip_gradient, a, out=unaligned)
  assert dst.tobytes() == before
  # No Py_buffer export may still pin either array after a failure.
  readonly.release()
  matrix.release()
  target.release()
  a.append(4)
  dst.append(0)
  ops.clip_gradient(a, out=dst)
  assert dst[-1] == 1
  a.pop()
  dst.pop()


# PEP 688 exporters make acquisition, failure and release observable.
class Exporter:
  def __init__(self, values, error=None):
    self.values = array("f", values)
    self.error = error
    self.active = 0
    self.released = 0

  def __buffer__(self, flags):
    if self.error:
      raise self.error
    self.active += 1
    return memoryview(self.values)

  def __release_buffer__(self, buffer):
    assert self.active > 0
    self.active -= 1
    self.released += 1
    assert ops.clip_gradient(2.0) == 1.0


source = Exporter([2.0, -3.0])
dst = Exporter([0.0, 0.0])
assert ops.scaled_add(source, source, 0.5, out=dst) is dst
assert dst.values.tolist() == [3, -4.5]
assert (source.released, dst.released) == (2, 1)
error = LookupError("export failed")
broken = Exporter([], error)
assert fails(LookupError, ops.scaled_add, source, broken, 2, out=dst) is error
assert fails(LookupError, ops.clip_gradient, source, out=broken) is error
assert (source.released, dst.released) == (4, 1)
for _ in range(250):
  fails(ValueError, ops.clip_gradient, source, out=source)
  assert ops.squared_relu(source, out=dst) is dst
assert (source.released, dst.released) == (754, 251)
assert source.active == dst.active == broken.active == 0
assert broken.released == 0
# Tracebacks on the original Python error may legitimately hold arguments.
error.__traceback__ = None
ref = weakref.ref(source)
del source
gc.collect()
assert ref() is None
assert "torch" not in sys.modules
print("CPU kernel buffers passed")
