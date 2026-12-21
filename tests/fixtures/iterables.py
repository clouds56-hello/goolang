"""Keep the producer in control of every pass and every next call."""

import sys
sys.path.insert(0, ".")
import client
import iterable_api as api

assert client.collections() == [3, 7, 6, 131, 15, 1, 0, -1, 0]
assert client.combined() == "6 ab"
assert client.keys() == "abcdef"

def rejected(call):
  try:
    call()
  except TypeError:
    return
  raise AssertionError("expected a class or item check to fail")


events = []


class Source(api.Other):
  def __init__(self, rows):
    self.rows = rows

  def __iter__(self):
    events.append("iter")
    return Cursor(self.rows)

  def __len__(self):
    raise AssertionError("unexpected length query")


class Cursor:
  def __init__(self, rows):
    self.values = iter(rows)

  def __iter__(self):
    events.append("resume")
    return self

  def __next__(self):
    events.append("next")
    return next(self.values)


class Sequence:
  def __getitem__(self, index):
    return [3, 5][index]


rows = Source([3, 5])
assert client.keep(rows) is rows
assert client.checked(rows) is rows
assert client.forward(rows)() is rows
assert client.other(rows) is rows
assert not events
assert client.first(rows) == 3
assert events == ["iter", "next"]
rows.rows[0] = 7
assert client.consume()(rows) == [8, 6]
assert events == ["iter", "next", "iter", "next", "next", "next"]
events.clear()

cursor = Cursor([7, False, 12])
assert client.widen(cursor) is client.keep(cursor) is cursor
assert not events
assert client.first(cursor) == 7
assert events == ["resume", "next"]
guards = []
rejected(lambda: client.guard(cursor, guards.append))
assert not guards
assert events == ["resume", "next"] * 2
assert client.consume()(cursor) == [13]
assert events == ["resume", "next"] * 3 + ["next"]
assert client.first(cursor) == -1
assert client.recover([True])
assert not client.recover([1])
assert client.optional([None, 1, None]) == [None, 1, None]
assert client.nested([[1, -3], (n for n in [0, 3])]) == [2, 4]
rejected(lambda: client.nested([[1], 3]))
assert client.dynamic(Sequence()) == [3, 5]
rejected(lambda: client.keep(Sequence()))
rejected(lambda: client.checked(5))
rejected(lambda: client.other(api.Other()))
rejected(lambda: client.active(api.Other()))
rejected(lambda: client.wrong())
assert client.active(None) == client.total(None) == -1
assert client.active(rows) == client.total([7, 5]) == 12
assert client.from_cursor(iter([2, 4])) == 6
assert client.select(rows, rows) == ["int", "int", "str", "str", "dynamic"]

batch = {"label": "train", "count": 2}
assert client.batch([batch]) is batch
assert client.batch([{}]) == {}
assert client.label([batch]) == [("TRAIN", 3)]
stream = api.Child([batch])
assert client.inherited(stream) == ["CHILD"]
assert client.counts(stream) == [2]
batch["count"] = 5
assert client.counts(stream) == [5]
stream.batches = [False]
rejected(lambda: client.counts(stream))
assert client.local([[1]]) == ["dynamic", "dynamic"]

failure = RuntimeError("next failed")


def faulty():
  yield 17
  raise failure


cursor = faulty()
assert client.first(cursor) == 17
try:
  client.first(cursor)
except RuntimeError as error:
  assert error is failure
else:
  raise AssertionError("expected the producer's exception")
