"""Python owns the mapping and decides when and how to produce a field."""

from collections import UserDict
from collections.abc import Mapping
import gc
import sys
from types import ModuleType

sys.path.insert(0, ".")
api = ModuleType("mapping_api")
sys.modules["mapping_api"] = api


class Provider:
  def __init__(self, row):
    self.fields = row

  def current(self):
    return self.fields


api.Provider = Provider
api.incoming = lambda make: make()
api.mirror = api.snapshot = api.mutable = lambda row: row
api.objects = api.integers = api.mirror
api.empty = len
api.total = lambda rows: sum(row["steps"] for row in rows)
api.choose = lambda row: row["x"]

import client


def failure(kind, function, *args):
  try:
    function(*args)
  except kind as error:
    return error
  raise AssertionError(f"{function} did not raise {kind}")


events = []
missing = KeyError("absent")


class LookupOnly(Mapping):
  def __init__(self):
    self.data = {"steps": 3, "bad": object()}

  def __getitem__(self, name):
    events.append(("read", name))
    gc.collect()
    assert client.read({"inside": 9}, "inside") == 9
    if name not in self.data:
      raise missing
    return self.data[name]

  def __len__(self):
    raise AssertionError("measured the mapping")

  def __iter__(self):
    raise AssertionError("scanned the mapping")

  def get(self, name, *defaults):
    events.append(("get", name, defaults))
    return super().get(name, *defaults)


source = LookupOnly()
for f in (client.keep, client.live, client.checked, client.as_keys):
  assert f(source) is source
assert events == []
assert client.read(source, "steps") == 3
assert events == [("read", "steps")]
assert failure(KeyError, client.read, source, "gone") is missing
failure(TypeError, client.read, source, "bad")
for f in (client.keep, client.live, client.checked):
  failure(TypeError, f, [])
assert client.field(Provider(source), "steps") == 6
assert client.local({"id": "Go"}) == "GOgo"
assert client.nested({"stats": source, "unread": None}, "steps") == 3
assert client.integer({7: "seven"}, 7) == "SEVEN"
assert client.reference(source, "bad") is source.data["bad"]
assert client.optional(source, "missing") is None
assert client.optional(source, "steps") == 3
assert client.fallback(source, "missing") == 5
assert client.varied(source, "missing") == "absent"
assert client.varied(source, "steps") == 3
fallback = []
assert client.unknown(source, fallback) is fallback
failure(TypeError, client.fallback, source, "bad")

events.clear()
make = lambda: events.append("make") or source
key = lambda: events.append("key") or "steps"
value = lambda: events.append("value") or 5
assert client.ordered(make, key) == 3
assert events == ["make", "key", ("read", "steps")]
events.clear()
assert client.default_order(make, key, value) == 3
assert events == ["make", "key", "value", ("get", "steps", (5,)), ("read", "steps")]

saved = client.read_later(source)
assert client.twice(source, lambda: source.data.update(steps=11)) == (3, 11)
gc.collect()
assert saved("steps") == 11
source.data["steps"] = False
failure(TypeError, saved, "steps")
source.data["steps"] = 13
assert saved("steps") == 13

row = {"z": 3, "a": 9}
assert client.keep(row) is row
assert client.snapshot(row) == row and client.snapshot(row) is not row
assert client.keys(row) == ["Z", "A"]
assert client.values(row) == [4, 10]
assert client.pairs(row) == [("Z", 4), ("A", 10)]
pending = client.unconsumed(row)
row["q"] = 7
assert list(pending) == [3, 9, 7]
assert client.first({"ok": 2, 1: 3}) == "OK"
failure(TypeError, client.keys, {1: 9})
failure(TypeError, client.values, {"x": "bad"})
failure(TypeError, client.pairs, {"a": 2, "bad": False})
other = UserDict(row)
assert client.keep(other) is other
assert client.forward(lambda **kwargs: list(kwargs.items()), other) == list(row.items())
mutable = []
assert client.mutable({"x": mutable}, "x") is mutable
assert client.names({"one": [], "two": None}) == ["ONE", "TWO"]
assert client.accept_any() == {"n": 3, "m": 5}
assert client.any_key({7: 8}) == 9
assert client.literals() == (0, 0, 1, 3)
assert client.choices({"x": 1}, {"x": 2}) == ["int", "str", "dynamic"]
