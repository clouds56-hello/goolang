"""Exercise typed iter and next through the original Python protocol."""

import sys
sys.path.insert(0, ".")
from iterator_api import Entry, Table
import client

assert client.local(iter(["ok"])) == "OK"
assert client.calls(iter([1, 2, 3, 4])) == ["cursor", "int", "int", "int", "int"]
assert client.apply([iter([5]), iter([])]) == [6, 1]

events = []


class Cursor:
  def __init__(self, rows):
    self.rows = iter(rows)

  def __iter__(self):
    events.append("iter")
    return self

  def __next__(self):
    events.append("next")
    return next(self.rows)

  def __len__(self):
    raise AssertionError("unexpected length query")


def raises(expected, f, *args):
  try:
    f(*args)
  except expected as error:
    return error
  raise AssertionError((expected, f))


xs = Cursor([1, 2, 3])
assert client.start(xs) is xs
assert events == ["iter"]
assert client.read(xs) == 1
assert client.maybe(xs) == 2
assert client.default_value(xs, -1) == 3
assert client.maybe(xs) is None
assert client.default_value(xs, -1) == -1
raises(StopIteration, client.read, xs)
assert client.recover(xs)
assert events == ["iter"] + ["next"] * 7

end = StopIteration("finished")


class Finished(Cursor):
  def __next__(self):
    raise end


assert raises(StopIteration, client.read, Finished([])) is end
assert client.maybe(Finished([])) is None
events.clear()
xs = Cursor([5, 8])


def make():
  events.append("source")
  return xs


def fallback():
  events.append("fallback")
  return 7


assert [client.first(make, fallback) for _ in range(3)] == [5, 8, 7]
assert events == ["source", "iter", "fallback", "next"] * 3
events.clear()
failure = ValueError("unavailable")


def fail():
  raise failure


assert raises(ValueError, client.first, make, fail) is failure
assert events == ["source", "iter"]

events.clear()
xs = Cursor([11, 19, 23])
assert client.first(make, lambda: next(xs)) == 19
assert events == ["source", "iter", "next", "next"]
assert client.read(xs) == 23


class Unavailable:
  def __iter__(self):
    raise failure


events.clear()
assert raises(ValueError, client.first, Unavailable, fallback) is failure
assert not events


def faulty():
  yield 4
  raise failure


bad = faulty()
assert client.read(bad) == 4
assert raises(ValueError, client.maybe, bad) is failure
assert client.maybe(bad) is None

xs = iter([False, 3, "oops", None, 7])
raises(TypeError, client.read, xs)
assert client.read(xs) == 3
raises(TypeError, client.maybe, xs)
assert client.maybe(xs) is None
assert client.read(xs) == 7
assert client.mixed(xs, None) is None
assert client.mixed(xs, 10) == 10
assert client.describe(iter([7])) == "8"
assert client.describe(xs) == "EMPTY"
assert client.inferred(Table(iter(["foo"]))) == "FOO"
assert client.declared(Table(iter([9]))) == 10

a, b = Entry(1), Entry(2)
entries = iter([a])
assert client.entry(entries, b) is a
assert client.entry(entries, b) is b
batch = {"count": 4, "label": "hello"}
assert client.pair(iter([("train", batch)])) == ("TRAIN", 4)
assert client.peek([batch]) is batch
assert client.peek([]) is None
assert client.peek_name([batch]) == "HELLO"
batch["label"] = "train"
assert client.peek_name([batch]) == "TRAIN"
assert client.peek_name([{}]) == "MISSING"
raises(StopIteration, client.peek_name, [])
raises(TypeError, client.peek, [{"label": 0}])
raises(KeyError, client.peek, [{}])

sentinel = object()
assert client.shadow(xs, lambda stream: stream) is xs
assert client.stored(iter([sentinel])) is sentinel
assert client.raw(iter([1, 2])) == ["dynamic"] * 4
assert client.ambiguous(xs, sentinel) is sentinel
assert client.ambiguous(iter(["untyped"]), sentinel) == "untyped"
assert client.mutable(xs) == [1, 2]
assert client.indirect(iter([sentinel])) is sentinel
raises(TypeError, client.indirect, [])
read = iter([7, 9, sentinel]).__next__
assert list(client.sentinel(read, sentinel)) == [7, 9]
assert client.spread(xs, (sentinel,)) is sentinel
raises(TypeError, client.keywords, xs)
raises(TypeError, client.extra, xs)
raises(TypeError, client.missing)
