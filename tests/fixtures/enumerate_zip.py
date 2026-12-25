"""Compare the observable iteration traces with CPython itself."""

import sys
sys.path.insert(0, ".")
import client

assert client.from_source(["a", "b"]) == [(1, "A"), (2, "B")]
assert client.single([1, 4]) == [(2,), (5,)]
assert client.nested(["a"], [2]) == (0, ("a", 2))
assert client.nested([], []) is None
client.declared(["a"], [3])

assert client.types(["x"], [2], (["one"],)) == ["pairs", "positions", "single"] + ["dynamic"] * 6
assert client.shadow(["x"], lambda rows: rows[0]) == "x"
assert client.positions(["a", "b"], 2**96) == [(2**96, "A"), (2**96 + 1, "B")]
assert client.positions(["a", "b"], -2**80) == [(-2**80, "A"), (-2**80 + 1, "B")]
assert type(client.number(["a"], 0)) is enumerate
assert type(client.forward(["a"], [9])) is zip

batch = {"count": 4, "label": "train"}
rows = client.matrix(["train"], [batch], [5])
assert rows == [("TRAIN", batch, 9)] and rows[0][1] is batch
marker = object()
pairs = client.mixed([marker], [batch])
assert pairs[0][0] is marker and pairs[0][1] is batch


def raises(kind, f, *args):
  try:
    f(*args)
  except kind as error:
    return error
  raise AssertionError((kind, f))


events = []


class Trace:
  def __init__(self, name, data):
    self.name = name
    self.rows = iter(data)

  def __iter__(self):
    events.append(("iter", self.name))
    return self

  def __next__(self):
    events.append(("next", self.name))
    return next(self.rows)

  def __len__(self):
    raise AssertionError("no length query")


def trace_pair(call, a, b, strict):
  events.clear()
  left = Trace("a", a)
  right = Trace("b", b)
  try:
    result = call(left, right, strict)
  except ValueError as error:
    result = str(error)
  return result, events.copy(), list(left.rows), list(right.rows)


def reference(a, b, strict):
  return [(name.upper(), n + 1) for name, n in zip(a, b, strict=strict)]


for a, b in [([], []), (["a", "b"], [3, 5]), (["x"], [1, 2, 3]), (["a", "b", "c"], [1])]:
  for strict in [False, True]:
    assert trace_pair(client.joined, a, b, strict) == trace_pair(reference, a, b, strict)
  assert client.short(a, b) == list(zip(a, b))

left = iter(["a", "b", "c"])
right = iter([2, 4])
assert client.first(left, right) == (-2, "A", 3)
assert next(left) == "b" and next(right) == 4
assert client.first([], []) is None
raises(ValueError, client.first, [], [3])

guards = []
left = iter(["a", "b"])
right = iter([False, 3])
raises(TypeError, client.guarded, left, right, guards.append)
assert not guards
assert next(left) == "b" and next(right) == 3
raises(TypeError, client.positions, [2], 0)
raises(TypeError, client.unexpected, ["x"])
raises(TypeError, client.extra, ["x"])
raises(TypeError, client.number, [], 2.5)
raises(ValueError, client.matrix, ["train"], [batch], [])
failure = RuntimeError("producer failed")


def faulty():
  yield 3
  raise failure


assert raises(RuntimeError, client.joined, ["a", "b"], faulty(), True) is failure


class Offset:
  def __index__(self):
    events.append("index")
    return 2**70


class Strict:
  def __bool__(self):
    events.append("bool")
    return True


def supply(key, value):
  def make():
    events.append(key)
    return value
  return make


def constructed(call):
  events.clear()
  rows = call(supply("offset", Offset()), supply("rows", Trace("names", ["ab"])))
  before = events.copy()
  data = [row for row in rows]
  return before, data, events.copy()


def combine(call):
  events.clear()
  rows = call(supply("a", Trace("names", ["ab"])), supply("b", Trace("ns", [2])), supply("mode", Strict()))
  before = events.copy()
  data = [row for row in rows]
  return before, data, events.copy()


assert constructed(client.from_keywords) == constructed(lambda n, xs: enumerate(start=n(), iterable=xs()))
assert combine(client.delayed) == combine(lambda a, b, flag: zip(a(), b(), strict=flag()))
