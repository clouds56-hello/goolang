"""Exercise the same shared dict on CPython bytecode and a native extension."""

import ctypes
import gc
import operator
import pickle
import sys
import weakref

sys.path.insert(0, ".")
import shared_api as goo


def fails(error, f, *args, **kwargs):
  try:
    f(*args, **kwargs)
  except error:
    return
  raise AssertionError((f, args, kwargs))


saved = []


def save(state, alias):
  assert isinstance(state, dict) and state is alias
  saved.append(state)


def change():
  d = saved[0]
  for entry in [(1, 1), ("n", True), ("n", "two"), ("n", None)]:
    fails(TypeError, operator.setitem, d, *entry)
    fails(TypeError, d.update, [entry])
    fails(TypeError, d.__init__, dict([entry]))
    fails(TypeError, operator.ior, d, dict([entry]))
  fails(TypeError, d.update, n=False)
  fails(TypeError, d.setdefault, "bad", False)
  assert d.setdefault("n", False) == 1
  assert d == {"n": 1}
  d["n"] += 1
  d.update(p=3)
  d.setdefault("q", 4)
  d |= {"remove": 0, "r": 5}
  assert d is saved[0]
  del d["remove"]
  assert d.pop("r") == 5
  fails(TypeError, d.update, [("accepted", 6), ("invalid", "six")])
  assert d.pop("accepted") == 6


assert goo.edit(save, change) == (["n", "p", "q"], [2, 3, 4], 3)
assert saved[0]["n"] == 2 and saved[1]["n"] == 5
assert goo.empty(lambda d: d.update(n=9)) == 9


def change_both(d, alias):
  assert isinstance(d, dict) and d is alias
  fails(TypeError, d.update, n="invalid")
  d["n"] += 1


assert goo.generic(change_both) == 2
original = {"n": 1}
assert goo.snapshot(original, change_both) == 2 and original["n"] == 1
exported = goo.exported()
fails(TypeError, exported.update, n=False)
assert goo.use_state(exported, change_both) == 2 and exported["n"] == 2
assert goo.use_state({"n": 1}, change_both) == 2

# A spawned worker can send a batch without exporting its generated class.
for protocol in (0, pickle.HIGHEST_PROTOCOL):
  a, b = pickle.loads(pickle.dumps((exported, exported), protocol))
  assert type(a) is dict and a is b and a == exported
  a["n"] = "new process"
  assert exported["n"] == 2


def score(state, alias):
  assert state is alias and state["n"] in (None, 4)
  fails(TypeError, state.update, n=False)
  state["n"] = 7


assert goo.nullable(score) == [7, 7]
scores = goo.scores()
assert scores == {"n": None}
assert goo.replace_score(scores, score) is scores and scores["n"] == 7
original_scores = {"n": 4, "other": None}
assert goo.replace_score(original_scores, score) == {"n": 7, "other": None}
assert original_scores["n"] == 4
assert goo.checked_scores(scores) is scores
assert goo.checked_scores(original_scores) == original_scores
fails(TypeError, goo.checked_scores, {"n": False})
assert goo.bad_score(lambda d: dict.__setitem__(d, "n", "invalid"))


def increment(row, alias):
  assert row is alias
  row["n"] += 1


optional = goo.exported()
assert goo.optional(None, increment) is None
assert goo.optional(optional, increment) is optional and optional["n"] == 3
assert goo.checked_optional(optional) is optional
assert goo.checked_optional(None) is None
plain = {"n": 3}
assert goo.optional(plain, increment) == {"n": 5} and plain["n"] == 3
fails(TypeError, goo.checked_optional, {"n": False})


def edit_optional(parent, child):
  assert parent["inner"] is child
  child["n"] += 1
  parent["inner"] = None
  fails(TypeError, parent.update, inner={"n": False})


assert goo.optional_child(edit_optional) is None


def swap(row, alias):
  assert row is alias and row == {"file": "train.txt", "n": 0}
  fails(TypeError, row.update, n=None)
  row["n"], row["file"] = row["file"], row["n"]


assert goo.fields(swap) == {"file": 0, "n": "train.txt"}


def replace(ids, alias):
  assert ids is alias and ids["ids"] == [1, None]
  fails(TypeError, ids.update, ids=[None, False])
  ids["ids"][1] = 9
  ids["ids"][0] = None


assert goo.mixed_lists(replace) == [None, 9]


def edit_children(outer, rows):
  # A values view reads the raw item without going through __getitem__.
  child, = outer.values()
  fails(TypeError, child.update, n=False)
  child["n"] = 3
  rows["ids"][0] = 4


assert goo.generic_children(edit_children) == (3, 4, 1)


def echo(state):
  saved.append(state)
  state["n"] += 1
  return state


assert goo.round_trip(echo) is saved[-1]


def nested(state, outer, rows):
  assert state is outer["inner"] is rows["batch"][0]
  fails(TypeError, operator.setitem, outer, "inner", {"n": "one"})
  fails(TypeError, operator.setitem, rows, "batch", [None])
  outer["inner"]["n"] = 9
  rows["batch"][0]["n"] += 1


assert goo.nested(nested) == 10


def batch(states):
  fails(TypeError, states[0].update, n=False)
  for state in states:
    state["n"] += 1


assert goo.many(batch) == 1025


def boundary(d):
  fails(TypeError, operator.setitem, d, True, 0)
  fails(TypeError, operator.setitem, d, 1, True)
  fails(OverflowError, d.update, {2**31: 0})
  fails(OverflowError, operator.setitem, d, 1, -2**31 - 1)
  assert d == {1: 2}
  d[1] = 2**31 - 1


def floats(d):
  fails(ValueError, operator.setitem, d, float("nan"), "nan")
  fails(TypeError, operator.setitem, d, 0, "int")
  d[-0.0] = "same"


assert goo.boundary(boundary) == 2**31 - 1
assert goo.floats(floats) == "same"
assert goo.letters(lambda d: d.update({98: "B"})) == "ABc"
assert goo.lists(lambda d: operator.setitem(d["ids"], 0, "bad")) == (1, 1)


def sets(ids, frozen, weights, first, second, third):
  assert ids is first and frozen is second and weights is third
  fails(TypeError, ids.update, ids=frozenset([4]))
  fails(TypeError, ids.update, ids={True})
  fails(OverflowError, ids.update, ids={2**31})
  fails(TypeError, frozen.update, tags={"seen"})
  fails(TypeError, frozen.update, tags=frozenset([2]))
  fails(ValueError, weights.update, weights={float("nan")})
  ids["ids"].remove(7)
  ids["ids"].add(9)
  frozen["tags"] = frozenset(["seen"])
  weights["weights"] = {2.5, 1.5, -0.0}
  ids["bad"] = {1}
  ids["bad"].add("bad")
  weights["bad"] = {1.5}
  weights["bad"].add(float("nan"))


def ranges(steps, alias):
  assert steps is alias and steps["xs"] == range(1, 11, 3)
  fails(TypeError, steps.update, xs=[1])
  fails(OverflowError, steps.update, xs=range(2**35, 2**35 + 1))
  wide = range(-2**31, 2**31 - 1)
  fails(OverflowError, steps.update, xs=wide)
  steps["xs"] = range(7, 1, -2)
  dict.__setitem__(steps, "bad", wide)


def views(views, alias):
  assert views is alias and views["x"].tobytes() == b"bcd"
  views["x"][0] = 1
  raw = bytearray(b"1X2Y")
  views["x"] = memoryview(raw)[1::2]
  raw[1] = 0
  views["y"] = memoryview(b"abcde")[::-2]
  multi = memoryview(b"abcd").cast("B", shape=[2, 2])
  fails(TypeError, views.update, x=multi)
  fails(TypeError, views.update, x=memoryview(b"abcd").cast("I"))
  fails(TypeError, views.update, x=b"ab")
  dict.__setitem__(views, "bad", multi)
  views["released"] = memoryview(b"")
  views["released"].release()


goo.sets(sets)
goo.ranges(ranges)
goo.views(views)


# These two entry points bypass a Python subclass's assignment hook.
set_item = ctypes.pythonapi.PyDict_SetItem
set_item.argtypes = [ctypes.py_object] * 3
set_item.restype = ctypes.c_int
for write in (dict.__setitem__, set_item):
  assert goo.bypass(lambda d: write(d, "n", "bad")) == 2
  fails(TypeError, goo.bad_key, lambda d: write(d, 0, 1))
  fails(ValueError, goo.bad_float, lambda d: write(d, float("nan"), "bad"))


class Token:
  pass


def lifetime():
  states = []
  token = Token()
  read = goo.retain(lambda *args: states.extend(args), token)
  state, refs = states
  for i in range(100):
    state["n"] = i
    assert read() == (i, token)
  assert refs["token"] is token
  refs["self"] = refs
  restored = pickle.loads(pickle.dumps(refs))
  assert restored["self"] is restored
  token.read = read
  return weakref.ref(token)


refs = [lifetime() for _ in range(4)]
gc.collect()
assert all(ref() is None for ref in refs)
