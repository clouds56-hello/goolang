"""Pass typed batches through retained Goo functions on both Python hosts."""

from concurrent.futures import ThreadPoolExecutor
import gc
import importlib.util
import sys
import weakref

spec = importlib.util.spec_from_file_location("batch_api", sys.argv[1])
api = importlib.util.module_from_spec(spec)
spec.loader.exec_module(api)


def fails(kind, f, *args):
  try:
    f(*args)
  except kind as error:
    return str(error)
  raise AssertionError((kind, f))


class Box:
  pass


class OtherList(list):
  def __iter__(self):
    raise AssertionError("unexpected iteration")


class OtherInt(int):
  def __int__(self):
    raise AssertionError("unexpected coercion")


window = api.window(2)
pending = map(window, [[1, 3, 5], [], [-2**31, 2**31-1]])
assert next(pending) == ([1, 3], [3, 5])
assert fails(ValueError, next, pending) == "row too short"
assert next(pending) == ([-2**31], [2**31-1])
fails(TypeError, window, [1, OtherInt(3)])
fails(OverflowError, window, [2**31, True])
fails(TypeError, window, [True, 2**31])
fails(OverflowError, window, [None] * (2**22 + 1))
assert window([0, 2]) == ([0], [2])
wide = api.wide()
fields = tuple(range(300))
assert wide(fields) == fields
fails(TypeError, wide, fields[:-1] + (False,))
fails(TypeError, wide, fields + (300,))

events = []
observe = api.observe(events.append)
marker = Box()
data = bytearray(b"abc")
ids = [4, 2]
row = (ids, data, marker)
source = [row, row]
tag = [2**128]
for bad in [
  OtherList(source), tuple(source), iter(source), [row, list(row)], [row, row[:-1]],
  [row, (OtherList(ids), data, marker)], [row, (ids, bytes(data), marker)],
  [row, ([2, False], data, marker)], [row, ([2.0], data, marker)],
]:
  fails(TypeError, observe, tag, bad)
fails(TypeError, observe, [True], source)
fails(OverflowError, observe, tag, [row, ([2**31], data, marker)])
assert not events
assert fails(ValueError, observe, tag, []) == "empty\x00海"
assert events == [tag] and events[0] is not tag
rows = observe(tag, source)
assert rows == source and rows is not source and events == [tag, tag]
for other in rows:
  assert other[0] is not ids and other[1] is not data and other[2] is marker
rows[0][0][0] = 0
rows[0][1][0] = 0
assert rows[1] == row and ids == [4, 2] and data == b"abc"

# Even repeated occurrences in a captured value get fresh mutable fields.
snapshot = api.snapshot(marker)
left, right = snapshot()
left[0][0][1] = 99
left[0][1][0] = 0
assert left[1] == row and left is not right and right == source
assert snapshot() == (source, source) and snapshot()[1][1][2] is marker
check = api.check()
assert fails(ValueError, check, False) == "invalid"
assert check(True) is None
failure = LookupError("original")
attempt = api.attempt(failure)
try:
  attempt([])
except LookupError as caught:
  assert caught is failure
else:
  raise AssertionError("lost exception")
fails(TypeError, api.attempt(LookupError), [])
fails(TypeError, api.attempt(marker), [])
opaque = [marker, data, source]
copied = attempt(opaque)
assert copied is not opaque and all(a is b for a, b in zip(opaque, copied))


def reenter(tags):
  if tags[0] < 0:
    raise failure
  if tags[0]:
    assert recursive([tags[0] - 1], source) == source


recursive = api.observe(reenter)
assert recursive([8], source) == source
try:
  recursive([-1], source)
except LookupError as caught:
  assert caught is failure
else:
  raise AssertionError("lost nested exception")
assert recursive([1], source) == source


def check_cleanup():
  obj = Box()
  bad = [(ids, data, obj), ([True], data, obj)]
  for _ in range(50):
    fails(TypeError, observe, [], bad)
  obj.callback = api.snapshot(obj)
  assert obj.callback()[0][0][2] is obj
  return weakref.ref(obj)


refs = [check_cleanup() for _ in range(10)]
gc.collect()
assert all(ref() is None for ref in refs)


def threaded(i):
  fails(TypeError, window, [i, True])
  fails(ValueError, window, [i])
  assert snapshot() == (source, source)
  return window([i, i + 1])


del api
gc.collect()
with ThreadPoolExecutor(max_workers=4) as pool:
  assert list(pool.map(threaded, range(100))) == [([i], [i+1]) for i in range(100)]
