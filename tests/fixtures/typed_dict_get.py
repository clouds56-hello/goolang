"""Check get itself, including eager defaults and custom method dispatch."""

import sys
sys.path.insert(0, ".")

import client
from boxes import Token


def rejects(call, *args):
  try:
    call(*args)
  except TypeError as error:
    assert 'get("count")' in str(error), str(error)
    return
  raise AssertionError("expected a return type error")


assert client.count({}) is None
assert client.source({}) is None
assert client.label({"label": None}) is None
assert client.label({"label": "text"}) == "text"
assert client.fallback({}, -2) == -2
assert client.fallback({"count": 2 ** 80}, -2) == 2 ** 80
assert client.maybe({}, None) is None
assert client.maybe({}, -2) == -2
assert client.maybe({"count": 6}, None) == 6
assert client.describe({}, "none") == "NONE"
assert client.describe({"count": 7}, "none") == "8"
assert client.names([{"source": "a"}, {}], "b") == ["A", "B"]
assert client.explicit({"count": "read"}) == "READ"
assert client.local({"count": "local"}) == "LOCAL"
rejects(client.count, {"count": False})
rejects(client.fallback, {"count": None}, 42)
assert client.recover({"count": "bad"})
assert not client.recover({})
assert client.count({"count": None}) is None

one, two = Token(), Token()
assert client.live({}, one) is one
assert client.live({"value": two}, one) is two
assert client.pair({}, ("one", one)) == ("one", one)
assert client.pair({"pair": ("two", two)}, ("one", one)) == ("two", two)
parent = {"count": 2}
row = {"previous": parent, "count": one, "invalid": two}
assert client.parent(row, {}) is parent
assert client.parent({}, parent) is parent
assert client.outer(row) == 2
assert client.outer({}) is None
assert client.outer({"previous": {}}) is None
assert client.argument({}, one) is one
assert client.argument(row, two) is one
assert client.key(row, "count") is one
assert client.saved(row)("count") is one
assert client.unknown(row) is two
assert client.multiple(row, {}) is parent
codes = [1, 2]
assert client.mutable({}) is None
assert client.mutable({"codes": codes}) is codes and codes == [7, 2]

events = []
failure = RuntimeError("user get failed")


class Observed(dict):
  def __getattribute__(self, name):
    if name == "get":
      events.append("bind")
    return super().__getattribute__(name)

  def __contains__(self, key):
    raise AssertionError("unexpected membership test")

  def __getitem__(self, key):
    raise AssertionError("unexpected subscript")

  def get(self, *args, **kwargs):
    events.append(("invoke", args, kwargs))
    if kwargs or len(args) > 2:
      return one
    if args == ("count", 9):
      raise failure
    return super().get(*args)


live = Observed(count=6)


def make():
  events.append("receiver")
  return live


def supply():
  events.append("default")
  return 5


assert client.order(make, supply) == 6
assert events == ["receiver", "bind", "default", ("invoke", ("count", 5), {})]


def replace():
  live["count"] = 12
  return 3


assert client.order(make, replace) == 12
events.clear()
assert client.order(lambda: Observed(), supply) == 5
assert events == ["bind", "default", ("invoke", ("count", 5), {})]
events.clear()
try:
  client.order(make, lambda: 9)
except RuntimeError as caught:
  assert caught is failure
else:
  raise AssertionError("lost Python exception")
assert events == ["receiver", "bind", ("invoke", ("count", 9), {})]
events.clear()
try:
  client.order(make, lambda: "bad default")
except TypeError:
  pass
else:
  raise AssertionError("default was not checked before get")
assert events == ["receiver", "bind"]
assert client.keyword(live) is one
assert client.extra(live) is one
assert client.spread(Observed(count=two), (0,)) is two
