"""Compare single Python operations, evaluation order and live views."""

from contextlib import suppress
import gc
from pathlib import Path
import sys
from types import ModuleType, SimpleNamespace
import weakref

sys.path.insert(0, str(Path.cwd()))
grid = ModuleType("goo_grid")
sys.modules["goo_grid"] = grid
import access as api


class Marker:
  def __index__(self):
    raise AssertionError("coerced an opaque bound")


class Grid:
  def __init__(self, result=None, error=None):
    self.result = result
    self.error = error

  def __len__(self):
    raise AssertionError("looked up length")

  def __getitem__(self, key):
    gc.collect()
    events.append(("get", key))
    if self.error:
      raise self.error
    return self.result

  def __setitem__(self, key, value):
    gc.collect()
    events.append(("set", key, value))
    if self.error:
      raise self.error


def effect(name, value):
  def run():
    gc.collect()
    events.append(name)
    if isinstance(value, BaseException):
      raise value
    return value
  return run


def fails(call, error):
  try:
    call()
  except Exception as e:
    assert e is error
  else:
    raise AssertionError("expected an exception")


for x in [[], [1], [1, 2, 3, 4], "ab😀cd", b"\0ab", (True, False)]:
  assert api.rows(x) == x[:]
  assert api.tail(x) == x[-3:]
  assert api.trim(x) == x[1:-1]
  assert api.reverse(x) == x[::-1]
assert api.filtered([-1, 0, 1, 2, 3]) == [1, 2]
assert api.upper("asß") == "asß"[1:].upper()
a = [1, 2, 3, 4]
api.replace(a, [5])
api.insert(a)
assert a == [1, 50, 51, 5, 4]
view = memoryview(bytearray(b"12345"))
api.replace(view, b"abc")
api.tail(view)[0] = 120
assert view.tobytes() == b"1axc5"

events = []
key, result, start, stop = Marker(), Marker(), Marker(), Marker()
receiver = Grid(result)
assert api.scalar(receiver, key) is result
assert api.single(receiver, key) is result
assert api.column(receiver, -2) is result
assert api.raw(receiver, start, stop) is result
assert api.ranged(receiver) is result
assert events == [
  ("get", key), ("get", (key,)), ("get", (slice(None), -2)),
  ("get", (slice(start, stop), slice(None), slice(None, -1),
    slice(-2, None), None, "x", 12345678901234567890)),
  ("get", range(3)),
], events
events.clear()
api.nested(SimpleNamespace(blocks=[receiver]), key)
assert api.dependent(receiver, 4) is result
assert api.dependent(receiver, 4, key) is key
assert api.rebind(receiver, key) is key
api.assign(receiver, 4, start)
assert events == [
  ("set", (slice(None), slice(1, None)), key), ("get", (slice(None, 4), -1)),
  ("set", (4, slice(7, 10)), 9), ("set", (slice(None), 4), start),
]
events.clear()
assert api.expand(receiver, key) is result
grid.items = [1, 2, 3]
grid.rows = receiver
api.imported(key)
assert grid.items == [1, 2, key]
assert events == [
  ("set", (slice(None, key), 2), key), ("get", (2, slice(None, key))),
  ("set", (slice(None), 2), key),
]

events.clear()
values = [receiver, key, start, stop, result]
args = [effect(i, v) for i, v in enumerate(values)]
api.ordered(*args)
assert events == [0, 1, 2, 3, 4, ("set", (key, slice(start, stop)), result)]
events.clear()
assert api.ordered_read(*args[:-1]) is result
assert events == [0, 2, 3, 1, ("get", (slice(start, stop), key))]
error = LookupError("bad key")
for index in range(5):
  events.clear()
  calls = args.copy()
  calls[index] = effect(index, error)
  fails(lambda: api.ordered(*calls), error)
  assert events == list(range(index + 1))
events.clear()
assert api.stop(receiver, args[0]) == 9
assert api.before_stop(receiver, args[0]) == 5
assert api.guarded(receiver, True) == 7
assert not events
assert api.guarded(receiver, False) == 4
assert events == [("set", slice(None, 2), [1, 2])]
bad = Grid(error=error)
fails(lambda: api.column(bad, 0), error)
fails(lambda: api.assign(bad, key, result), error)
assert api.in_context(suppress(LookupError), bad, key) == 2
assert api.in_context(suppress(LookupError), receiver, key) == 1


class Reenter:
  def __getitem__(self, index):
    assert index == (slice(None), -1)
    return api.trim("123")


assert api.column(Reenter(), -1) == "2"


def lifetime():
  target = Grid()
  marker = Marker()
  callback = api.capture(target, marker)
  target.result = callback
  assert callback(marker) is callback
  assert events[-2:] == [
    ("set", (slice(marker, None), 0), marker), ("get", (0, slice(None, marker))),
  ]
  for _ in range(4):
    with suppress(ValueError):
      api.raw(Grid(error=ValueError()), marker, target)
    with suppress(ValueError):
      api.assign(Grid(error=ValueError()), marker, target)
    events.clear()
  return weakref.ref(target), weakref.ref(marker)


refs = [ref for _ in range(3) for ref in lifetime()]
gc.collect()
assert all(ref() is None for ref in refs)
