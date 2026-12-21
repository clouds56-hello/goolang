import gc
import sys
import weakref
from collections.abc import Sequence

sys.path.insert(0, ".")
from datasets import Batch
import client

def fails(kind, fn, *args):
  try:
    fn(*args)
  except kind as error:
    return error
  raise AssertionError(f"expected {kind} from {fn}")

class Records:
  def __init__(self, items):
    self.items = items
    self.log = []
    self.__len__ = lambda: 0
    self.__getitem__ = lambda key: "shadowed"

  def __len__(self):
    self.log.append("len")
    return len(self.items)

  def __getitem__(self, key):
    self.log.append(key)
    return self.items[key]

rows = Records([4, object(), 9])
assert not isinstance(rows, Sequence)
assert client.endpoints(rows) == (4, 9)
assert rows.log == [0, "len", 2]
fails(TypeError, client.registered, rows)
assert rows.log == [0, "len", 2]
assert client.registered([object(), 8]) == 9
assert client.registered((2, 7)) == 8

rows.log.clear()
get = client.saved(rows)
assert not rows.log
rows.items[0] = 10
assert get(0) == 10
assert rows.log == [0]
assert "getitem" in str(fails(TypeError, get, 1))
assert not client.catch_read([])
assert client.catch_read(rows)
fails(IndexError, get, 10)

marker = object()
rows.items.append(marker)
original, last = client.arbitrary(rows)
assert original is rows and last is marker
del original
ref = weakref.ref(rows)
del rows
gc.collect()
assert ref() is not None and get(0) == 10
del get
gc.collect()
assert ref() is None

batch = Batch()
original, last = client.known(batch)
assert original is batch and last == 8
Batch.__getitem__ = lambda self, i: "wrong"
fails(TypeError, client.known, batch)
Batch.__getitem__ = lambda self, i: 5
assert client.known(batch)[1] == 5

for read in client.by_key, client.dynamic_key, client.native_key:
  assert read({"a": 5}, "a") == 5
data = {"a": 5, "unused": object()}
for read in client.by_key, client.dynamic_key:
  assert read(data, "a") == 5
  assert fails(KeyError, read, data, "missing").args == ("missing",)
  fails(TypeError, read, data, "unused")

class Large:
  def __len__(self):
    return 1 << 35

  def __getitem__(self, i):
    return i

assert client.wide(Large()) == (1 << 35) - 1
fails(OverflowError, client.length, Large())
fails(TypeError, client.length, object())
fails(ValueError, client.length, type("Invalid", (), {"__len__": lambda self: -1})())

failure = RuntimeError("dataset")
class Broken:
  def __len__(self):
    raise failure

  def __getitem__(self, key):
    raise failure

assert fails(RuntimeError, client.length, Broken()) is failure
assert fails(RuntimeError, client.endpoints, Broken()) is failure
assert not client.catch_read(Broken())
