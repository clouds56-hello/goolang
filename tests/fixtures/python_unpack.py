"""Check exact cardinality, binding order and one-shot Python parameters."""

from contextlib import suppress
import gc
from itertools import count
from pathlib import Path
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import unpacked as api


def fails(kind, call, *args, **kwargs):
  try:
    call(*args, **kwargs)
  except kind as error:
    return error
  raise AssertionError(f"{call} should have raised {kind}")


class Opaque:
  def __bool__(self):
    raise AssertionError("tested an item")

  def __eq__(self, _):
    raise AssertionError("compared an item")


class OneShot:
  def __init__(self, name, values):
    self.name = name
    self.values = iter(values)
    self.calls = 0
    self.requests = 0

  def __len__(self):
    raise AssertionError("requested a length")

  def __iter__(self):
    self.calls += 1
    assert self.calls == 1
    events.append(self.name)
    return self

  def __next__(self):
    self.requests += 1
    return next(self.values)


events = []
a, b = Opaque(), Opaque()
row = OneShot("pair", (a, None))
alias, x, y = api.pair(row=row)
assert alias is row and x is a and y is None and row.requests == 3
assert api.singleton(iter([b])) is b
assert api.inferred(iter([a, b])) is a
assert api.swap([a, b], None) == (None, b)
assert api.unpack_field((4, iter([3, 2]))) == 9
assert api.collect({"a": 1, "b": 0, "c": 2}.items()) == [("a", 1), ("c", 2)]
assert api.pair({"red": 1, "blue": 2})[1:] == ("red", "blue")
assert api.pair(b"ab")[1:] == (97, 98)
assert api.pair("海水")[1:] == ("海", "水")
assert api.direct([iter([2, 3]), iter([4, 5])]) == [5, 10]
assert api.callback()(iter([a, b])) == (b, a)
assert api.builtin() == 7


class Repeat:
  def __init__(self):
    self.n = 0

  def __iter__(self):
    self.n += 1
    yield self.n


assert api.unpack_twice(Repeat()) == (1, 2)
callbacks = api.each(iter([iter((a, None)), iter((None, b))]))
gc.collect()
assert [f() for f in callbacks] == [(a, None), (None, b)]

events.clear()
left = OneShot("left", [a, b])
right = OneShot("right", [None, 42])
outer = OneShot("outer", [left, right])
assert api.nested(lambda: outer) == (a, b, right, None)
assert events == ["outer", "left", "right"]
events.clear()
fails(ValueError, api.nested, lambda: [OneShot("never", []), (), ()])
assert not events
fails(ValueError, api.nested, lambda: [OneShot("first", []), OneShot("never", [])])
assert events == ["first"]

for call in (api.pair, api.ignore, api.shared):
  for source in (None, 12, object()):
    fails(TypeError, call, source)
  for size in (0, 1, 3, 40):
    source = OneShot("wrong", range(size))
    fails(ValueError, call, source)
    assert source.requests == min(size + 1, 3)
  source = count()
  fails(ValueError, call, source)
  assert next(source) == 3
for call in (api.collect, api.each):
  fails(ValueError, call, [(1, 2), (3,)])
assert api.context(suppress(ValueError), [1]) == 2
assert api.context(suppress(ValueError), [1, 2]) == 1
fails(TypeError, api.context, suppress(ValueError), 2)


def broken(size, error):
  yield from range(size)
  raise error


for size in range(3):
  error = RuntimeError("producer failed")
  assert fails(RuntimeError, api.pair, broken(size, error)) is error
seen = []
valid = OneShot("valid", ("x", 9))
rows = iter([("skip", -1), valid, ("end", 0), ()])
assert api.visit(rows, lambda *args: seen.append(args) or 7) == 7
assert seen == [(valid, "x", 9)] and next(rows) == ()

row = OneShot("shared", [a, b])
assert api.shared(row) == (a, b, a, b, row)
row = OneShot("replaced", [a, b])
assert api.shared(last=None, row=row) == (a, b, a, None, row)
row = OneShot("full", [a, b])
assert api.saved()(row, b, a, None) == (a, b, b, a, None)


def record(name, *values):
  events.append((name, *values))
  if name == "row":
    return OneShot("iteration", [a, b])
  if name == "score":
    return 42
  return None


events.clear()
assert api.created(record) == (a, b, None, 42)
assert events == [("row",), "iteration", ("first", a), ("score", None, b), ("body",)]
events.clear()
assert api.via_goo(record) == (a, b, None, 42)
assert events == [("explicit",), ("row",), "iteration", ("score", None, b), ("body",)]
events.clear()
fails(TypeError, api.created, record, score="wrong")
assert events == []
fails(ValueError, api.created, record, row=iter([b]))
assert events == []


def reenter():
  item = Opaque()
  ref = weakref.ref(item)
  yield item
  del item
  for _ in range(30):
    assert api.pair(iter([1, 2]))[1:] == (1, 2)
  gc.collect()
  assert ref() is not None
  yield ref


_, x, ref = api.pair(reenter())
assert x is ref()
del x
gc.collect()
assert ref() is None


def failed(size, refs):
  def source():
    for _ in range(size):
      item = Opaque()
      refs.append(weakref.ref(item))
      yield item
  fails(ValueError, api.ignore, source())


refs = []
for _ in range(80):
  failed(1, refs)
  failed(4, refs)
gc.collect()
assert all(ref() is None for ref in refs)

assert api.via_forward(OneShot("generic", [4, 1])) == 9
capture = api.from_static((OneShot("nested parameter", [a, b]), 11))
gc.collect()
assert capture() == (a, b, 11)
assert str(fails(ValueError, api.from_static, (iter([a, b]), -1))) == "negative"
