"""Verify typed items without peeking, copying or changing the stream."""

from pathlib import Path
import sys
sys.path.insert(0, str(Path.cwd()))
import client
from iterator_api import Child, Entry, Table, events


def rejects(f, *args):
  try:
    f(*args)
  except TypeError as error:
    return str(error)
  raise AssertionError("missing item or iterator check")


def supply(*values):
  for x in values:
    events.append(x)
    yield x


a = Entry(3)
b = Entry(5)
stream = supply(a, b, "invalid", a)
table = Table(stream)


def make():
  events.append("make")
  return table


assert client.first(make, lambda x: events.append("visit")) is a
assert events == ["make", "iter", a, "visit"]
b.value = 7
assert client.first(make, lambda x: events.append("visit")) is b
assert events[-4:] == ["make", "iter", b, "visit"]
events.clear()
assert "Row" in rejects(client.positive, table, lambda x: events.append("guard"))
assert events == ["iter", "invalid"]
assert client.positive(table, lambda x: True) == [3]
assert client.first(make, lambda x: 0) is None
assert client.total(Table(iter([1, 3]))) == 4
assert client.names(Table(iter(["go", "hi!"]))) == [("GO", 2), ("HI!", 3)]
assert client.untyped(Table(iter([a, b]))) == [4, 4]
assert client.inherited(Child()) == ["OK"]
assert client.generated(iter([("a", a), ("b", b)])) == [("A", a), ("B", b)]
rejects(client.generated, iter([("bad", 1)]))
assert client.numbers() == [1, 2, 3]
assert client.through_adapter(iter([2, 5])) == [3, 6]
assert [f() for f in client.saved(iter([1, 2, 3]))] == [2, 3, 4]
assert client.nested(iter([iter([-1, 1, 0]), iter([2, 3])])) == [1, 2, 3]
assert client.optional(iter([None, 42, None])) == [None, 42, None]
rejects(client.optional, iter([True]))
assert client.dynamic([a]) == [4]
row = [0]
assert client.update(row) is row and row == [77]
assert "Iterator" in rejects(client.wrong)
assert "Iterator" in rejects(client.keep, [3])
try:
  client.missing(table)
except AttributeError:
  pass
else:
  raise AssertionError("the protocol should not add a method")

events.clear()
source = supply(0, 3, False, 6)
assert client.keep(source) is source
assert client.maybe(source) is source and client.maybe(None) is None
assert events == []
client.skip(source, lambda x: events.append("stop"))
assert events == [0, 3, "stop"]
rejects(client.add_one, source)
assert events == [0, 3, "stop", False]
assert client.add_one(source) == [7]
assert client.add_one(source) == []

failure = LookupError("producer failed")


def broken():
  yield 4
  raise failure


try:
  client.add_one(broken())
except LookupError as error:
  assert error is failure
else:
  raise AssertionError("expected the original exception")


def halt(n):
  raise StopIteration("body")


source = iter([1, 2])
try:
  client.skip(source, halt)
except StopIteration as error:
  assert error.args == ("body",)
else:
  raise AssertionError("only the producer can signal exhaustion")
assert next(source) == 2
