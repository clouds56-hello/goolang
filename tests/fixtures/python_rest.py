"""Compare variable-width Python bindings with native Python unpacking."""

from contextlib import suppress
import gc
from pathlib import Path
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import rest as api


def fails(kind, fn, *args):
  try:
    fn(*args)
  except kind as error:
    return error
  raise AssertionError(f"expected {kind.__name__} from {fn}")


def split(row):
  first, *rest, last = row
  return first, rest, last


class Opaque:
  def __bool__(self):
    raise AssertionError("tested truth")

  def __eq__(self, other):
    raise AssertionError("tested equality")


first, last = Opaque(), Opaque()
values = [first, last, None, [], first, last]
for source in (list, tuple, iter):
  row = source(values)
  original, a, rest, b = api.split(row)
  assert original is row and a is first and b is last
  assert type(rest) is list and rest is not row
  assert all(x is y for x, y in zip(rest, values[1:-1], strict=True))
  assert api.edges(source(values)) == (first, last)
  original = source(values)
  result = api.all(original)
  assert result is not original and type(result) is list
  assert all(x is y for x, y in zip(result, values, strict=True))

assert api.split("海💡边")[1:] == ("海", ["💡"], "边")
assert api.batch(b"Goo") == ([71], 111, 111)
assert api.prefix({"x": 1, "y": 2}) == ("x", "y", [])
assert api.all(iter([])) == []
assert api.batch(iter([1, 2])) == ([], 1, 2)
assert api.inferred(iter([1, 2, 3])) == [2]
assert api.assign(range(4), last) == ([1, 2, 3], last)
assert api.indexed([iter(range(3)), iter(range(4))]) == [(0, [1, 2]), (1, [1, 2, 3])]
assert api.callback()(iter(values)) == (first, values[1:])
assert api.context(suppress(ValueError), [1]) == -1
assert api.context(suppress(ValueError), range(5)) == 3
fails(TypeError, api.split, None)
for fn in api.batch, api.prefix, api.edges, api.split:
  for count in (0, 1):
    error = fails(ValueError, fn, iter(range(count)))
    assert "expected at least 2" in str(error) and f"got {count}" in str(error)


class Logged:
  def __init__(self, row, events, hint=2):
    self.values = iter(row)
    self.events = events
    self.hint = hint

  def __iter__(self):
    self.events.append("iter")
    return self

  def __next__(self):
    self.events.append("next")
    return next(self.values)

  def __length_hint__(self):
    self.events.append("hint")
    if isinstance(self.hint, Exception):
      raise self.hint
    return self.hint


for hint in (0, 100, -1, "bad", LookupError("late hint")):
  expected, actual = [], []
  for action, events in ((split, expected), (api.split, actual)):
    source = Logged(range(4), events, hint)
    if hint == -1:
      fails(ValueError, action, source)
    elif hint == "bad":
      fails(TypeError, action, source)
    elif isinstance(hint, Exception):
      assert fails(LookupError, action, source) is hint
    else:
      assert action(source)[-3:] == (0, [1, 2], 3)
  assert actual == expected, (actual, expected)

events = []


def logged(name, data):
  for value in data:
    events.append(name)
    yield value
  events.append("end " + name)


def make():
  events.append("make")
  return logged("outer", [logged("left", [1, 2]), 3, 4, logged("right", [5, 6])])


assert api.nested(make) == (1, [2], [3, 4], [5], 6)
assert events == ["make", "outer", "outer", "outer", "outer", "end outer",
  "left", "left", "end left", "right", "right", "end right"]
events.clear()
fails(ValueError, api.nested, lambda: logged("outer", [logged("inner", [1])]))
assert events == ["outer", "end outer"]
row = iter(range(100))
api.discard(row)
assert list(row) == []
assert api.twice(iter(range(3))) == ([0, 1, 2], [])


def broken(n, error):
  yield from range(n)
  raise error


for n in (0, 1, 4, 500):
  failure = RuntimeError("iterator stopped")
  for fn in api.edges, api.discard, api.batch, api.split:
    assert fails(RuntimeError, fn, broken(n, failure)) is failure
  assert api.context(suppress(RuntimeError), broken(n, failure)) == -1

for fn in (api.shared, api.via_goo):
  row = iter(values)
  original, middle, other, keep = fn(row)
  assert original is row and middle is other and not list(row)
  gc.collect()
  a, items, b = keep()
  assert a is first and b is last and items is middle
  middle.append(b)
  assert keep()[1][-1] is b

seen = []
rows = [iter(range(i)) for i in (2, 3, 5)]
api.apply(rows, lambda *args: seen.append(args))
assert seen == [(rows[0], 0, [], 1), (rows[1], 0, [1], 2), (rows[2], 0, [1, 2, 3], 4)]
callbacks = api.capture(iter(range(i)) for i in (2, 3, 4))
assert [fn() for fn in callbacks] == [(0, [1], 2), (0, [1, 2], 3)]


def reenter(refs):
  for _ in range(140):
    value = Opaque()
    refs.append(weakref.ref(value))
    yield value
    del value
    assert api.batch(iter([1, 2, 3])) == ([1], 2, 3)
  gc.collect()
  assert all(ref() is not None for ref in refs)


refs = []
_, head, middle, tail = api.split(reenter(refs))
assert refs[0]() is head and refs[-1]() is tail
assert all(ref() is v for ref, v in zip(refs[1:-1], middle, strict=True))
del head, middle, tail
gc.collect()
assert all(ref() is None for ref in refs)


def ephemeral(refs, count, fail):
  for _ in range(count):
    value = Opaque()
    refs.append(weakref.ref(value))
    yield value
    del value
  if fail:
    raise ArithmeticError("partial row")


# Unwinding must release the iterator, any captured prefix and a
# partly built list, including when Goo suppresses the exception.
for count in (1, 2, 500):
  for fail in (False, True):
    refs = []
    size = api.context(suppress(ValueError, ArithmeticError), ephemeral(refs, count, fail))
    assert size == (-1 if fail or count == 1 else count - 2)
    gc.collect()
    assert len(refs) == count and all(ref() is None for ref in refs)
refs = []
fails(ValueError, api.batch, ephemeral(refs, 1, False))
gc.collect()
assert refs[0]() is None
