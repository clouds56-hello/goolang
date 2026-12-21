"""Observe exactly when Goo requests a Python sequence element."""

import gc
import sys
from collections.abc import Sequence

sys.path.insert(0, ".")
import client
from sequence_source import Holder


def failure(kind, function, *args):
  try:
    function(*args)
  except kind as error:
    return error
  raise AssertionError(f"{function} did not raise {kind}")


events = []
missing = IndexError("not loaded")


class Batch(Sequence):
  def __init__(self):
    self.data = {0: 2, -1: 7, 1: "wrong"}

  def __len__(self):
    raise AssertionError("unexpected length request")

  def __iter__(self):
    events.append("iter")
    yield self[0]
    yield self[1]
    raise AssertionError("unexpected third request")

  def __getitem__(self, index):
    events.append(index)
    if index == 100:
      raise missing
    return self.data[index]

  def __setitem__(self, index, value):
    events.append(("set", index))
    self.data[index] = value


batch = Batch()
for method in (client.keep, client.checked, client.live, client.widen, client.narrow):
  assert method(batch) is batch
  assert not events, events
assert client.direct(batch) == 9 and events == [0, -1]
events.clear()
assert client.field(Holder(batch)) == 9 and events == [0, -1]
events.clear()
assert client.ordered(lambda: events.append("make") or batch, lambda: events.append("key") or -1) == 7
assert events == ["make", "key", -1]
events.clear()
assert client.replace(batch, 5) == 5 and events == [("set", 0), 0]
events.clear()
assert client.pair(batch, lambda: batch.__setitem__(0, 8)) == (5, 8)
assert events == [0, ("set", 0), 0]
events.clear()
assert failure(IndexError, client.at, batch, 100) is missing and events == [100]
events.clear()
failure(TypeError, client.at, batch, 1)
assert events == [1]
events.clear()
for method in (client.now, client.take_one):
  assert method(batch) == 8 and events == ["iter", 0]
  events.clear()
failure(TypeError, client.increments, batch)
assert events == ["iter", 0, 1]
events.clear()
later = client.delayed(batch)
assert not events
batch.data[1] = 12
del batch
gc.collect()
assert later(1) == 12 and events == [1]

data = [2, object(), 7]
assert client.keep(data) is data and client.direct(data) == 9
failure(TypeError, client.snapshot, data)
failure(TypeError, client.at, data, 1)
assert client.sliced(data) == data[1:3]
assert client.indexed(data, slice(1, 3)) == data[1:3]
assert client.indexed(data, 1) is data[1]
assert client.any(data[1:]) is data[1]
row = [1, 2]
assert client.dynamic([row]) is row
assert client.names("train") == "TRAIN" and client.names(["DEV"]) == "dev"
failure(TypeError, client.names, [5])
failure(TypeError, client.either, [2])
cursor = iter([5, 6])
assert client.either(cursor) is cursor and next(cursor) == 5
assert client.increments((2, 7)) == [3, 8]
assert client.increments(range(3)) == [1, 2, 3]
assert client.at(b"ABC", -2) == 66
assert client.edges([[1], (5, 8)]) == 9
assert client.unpack([("train", 1)]) == ("TRAIN", 2)
assert client.optional([None]) is None and client.optional([4]) == 4
failure(TypeError, client.optional, [True])
assert client.literals() == (0, 2, 3, 2)
assert client.choices([2, 4], ["text"]) == ["int", "str", "dynamic"]
for method in (client.keep, client.checked, client.live, client.narrow):
  for wrong in ({0: 2}, iter([2]), (v for v in [2]), 12):
    failure(TypeError, method, wrong)


class Named(Batch):
  def __getitem__(self, key):
    assert key == "name"
    return "sample"


assert client.local(Named()) == "SAMPLE"


class External:
  def __len__(self):
    raise AssertionError("do not inspect a registered sequence")

  def __getitem__(self, key):
    return 11


external = External()
failure(TypeError, client.keep, external)
Sequence.register(External)
assert client.keep(external) is external
assert client.at(external, 0) == 11
