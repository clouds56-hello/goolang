"""A key declaration describes a successful read of the original object."""

import sys
from collections import UserDict

sys.path.insert(0, ".")
import literal_keys as api


def rejects(fn, *args):
  try:
    fn(*args)
  except TypeError as error:
    assert "count" in str(error), error
    return
  raise AssertionError("expected a checked read")


row = {}
assert api.live(row) is row
assert api.optional(row) is None
assert api.fallback(row, -4) == -4
assert api.choose(row, "none") == "NONE"
assert api.mutable(row) == [0]
other = {}
assert api.ambiguous(row, other) is other
try:
  api.count(row)
except KeyError as error:
  assert error.args == ("count",)
else:
  raise AssertionError("missing key")

row.update(count=3, items="field", child={"name": "goo"}, data=[], unknown=object())
row["next"] = row
row[""] = False
row["x-λ"] = "lambda"
assert api.item(row) == "FIELD" and api.items(row) == row.items()
assert api.child(row) == "GOO" and api.next(row) is row
assert api.empty(row) is False and api.escaped(row) == "LAMBDA"
assert api.data(row) is row["data"]
assert api.other(row) is api.unknown(row) is row["unknown"]
assert api.choose(row, "none") == "4"
assert api.dispatch(row, "count") == ("int", "dynamic", "int", "dynamic")
assert api.change(row, lambda: row.update(count=2 ** 80)) == (3, 2 ** 80)
api.assign(row, True)
assert row["count"] is True
rejects(api.count, row)
rejects(api.optional, row)
api.assign(row, "5")
rejects(api.fallback, row, 0)

events = []


class Custom(dict):
  def __getitem__(self, key):
    events.append(("item", key))
    return super().__getitem__(key)

  def __missing__(self, key):
    return 8

  def get(self, key, default=None):
    events.append(("get", key, default))
    return "ok" if key == "key" else 42


def make():
  events.append("make")
  return Custom()


def supply():
  events.append("supply")
  return 7


assert api.from_call(make) == 8
assert api.order(make, supply) == 42
assert events == ["make", ("item", "count"), "make", "supply", ("get", "count", 7)]
assert api.method(Custom()) == "OK"
box = UserDict(data=11)
assert api.separate(box) == (11, box.data, 11)

failure = LookupError("raised by Python")


class Broken(dict):
  def __getitem__(self, key):
    raise failure

  def get(self, key):
    raise failure


for fn in (api.count, api.optional):
  try:
    fn(Broken())
  except LookupError as error:
    assert error is failure
  else:
    raise AssertionError("swallowed Python exception")
