"""The container stays in Python. Goo validates the items it actually reads."""

from collections import UserDict, UserList
import sys
from types import ModuleType

sys.path.insert(0, ".")
api = ModuleType("live_containers")
api.matrix = api.mirror = api.tags = api.dynamic = api.counters = lambda x: x
api.count = len
api.stream = iter
api.choose = lambda values: values[0] if isinstance(values, list) else next(iter(values))


def step(state):
  assert isinstance(state, dict)
  state["n"] += 1


api.step = step
sys.modules[api.__name__] = api
import client


def fails(error, f, *args):
  try:
    f(*args)
  except error as e:
    return e
  raise AssertionError((f, args))


events = []


class NoScan(list):
  def __iter__(self):
    raise AssertionError("unexpected scan")

  def __len__(self):
    raise AssertionError("unexpected length check")

  def __getitem__(self, key):
    events.append(key)
    return super().__getitem__(key)


class NoKeys(dict):
  def __iter__(self):
    raise AssertionError("unexpected key scan")

  def items(self):
    raise AssertionError("unexpected item scan")

  def __getitem__(self, key):
    events.append(key)
    return super().__getitem__(key)


class NoMembers(set):
  def __iter__(self):
    raise AssertionError("unexpected set scan")


for check, value, wrong in (
  (client.as_list, NoScan([False]), (1,)),
  (client.lists, NoScan([False]), UserList([1])),
  (client.as_dict, NoKeys({1: None}), UserDict({"a": 1})),
  (client.dictionaries, NoKeys({1: None}), [("a", 1)]),
  (client.as_set, NoMembers({1}), frozenset({"a"})),
  (client.sets, NoMembers({1}), ["a"]),
):
  assert check(value) is value
  assert check(type(value)()).__class__ is type(value)
  fails(TypeError, check, wrong)
assert events == []

ids = NoScan([False, 8])
matrix = NoScan([ids, "bad row"])
assert client.cell(matrix) == 9 and events == [0, 1]
assert client.inferred(matrix) == 9 and events == [0, 1, 0, 1]
ids[1] = True
fails(TypeError, client.cell, matrix)
fails(TypeError, client.inferred, matrix)
fails(TypeError, client.cell, [(1, 2)])
fails(IndexError, client.cell, [[]])
fails(TypeError, client.inferred, ((1, 2),))
fails(OverflowError, client.narrow, [2**31])
assert client.narrow([-2**31, None]) == -2**31
assert client.row([("a", 1.0), ("b", "bad")], 0) == ("a", 1.0)
fails(TypeError, client.row, [("a", 1.0), ("b", "bad")], -1)
fails(TypeError, client.row, [("a",)], 0)
fails(TypeError, client.row, [["a", 1.0]], 0)

xs = [1, "unread"]
assert client.first(xs) == 1
fails(TypeError, client.first, [False, 1])
fails(TypeError, client.snapshot, xs)
assert client.later(xs, lambda: xs.__setitem__(0, 3)) == (1, 3)
assert client.fill(xs, 5) == xs[0] == 5
fails(TypeError, client.later, xs, lambda: xs.__setitem__(0, False))
assert client.sequence(xs) is xs and client.back(xs) is xs
fails(TypeError, client.back, (1, 2))

row = NoKeys(n=2, other=None)
events.clear()
assert client.mapping(row) is row
assert client.value(row, "n") == 2 and events == ["n"]
assert client.write(row, 4) == 4 and row.get("n") == 4
fails(TypeError, client.value, row, "other")
fails(KeyError, client.value, row, "absent")
assert client.optional(row, "absent") is None
assert client.fallback(row, "absent") == 5
fails(TypeError, client.fallback, {"n": "bad"}, "n")
assert client.keys({"n": None}) == ["n"]
assert client.values({"a": 2, "b": 1}) == [2, 1]
assert client.items({"a": 1}) == [("a", 1)]
fails(TypeError, client.keys, {1: 1})
fails(TypeError, client.values, {"a": False})
fails(TypeError, client.items, {"a": "bad"})

groups = {"ids": ids, "bad": None}
assert client.groups(groups) is groups and client.live_ids(groups) is ids
fails(TypeError, client.live_ids, {"ids": ()})
token = object()
assert client.dynamic({7: [token]}) is token
assert client.stream([3], {"tag"}) == (3, "tag", 3)

tags = {"a", "z"}
assert client.iterable(tags) is tags
assert sorted(client.labels(tags)) == ["A", "Z"]
assert client.pop({"tag"}) == "tag"
fails(TypeError, client.labels, {1})
assert client.classes([5], {"ok"}) == (5, "ok")
assert client.inputs() == (2, 0, 3)


def same(live, state):
  assert live is state and state["n"] == 2
  fails(TypeError, state.update, {"n": True})
  live["n"] += 1


assert client.shared(same) == 4
assert client.overloads() == ("goo", "python")


def change(state, xs):
  assert state["ids"] is xs
  fails(TypeError, state.update, {"ids": (3,)})
  state["ids"][0] = False


assert client.nested([7], change)


def add_tag(state, tags):
  assert state["tags"] is tags
  fails(TypeError, state.update, {"tags": ["bad"]})
  state["tags"].add("seen")


tags = set()
assert client.shared_set(tags, add_tag) == ["seen"]
assert tags == {"seen"}
