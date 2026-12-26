import sys

sys.path.insert(0, ".")
import fresh

obj = object()
out = fresh.dynamic(obj)
assert type(out) is dict and type(out["a"]) is list
assert out == {
  "a": [1, "two", None, obj, None, [], {}],
  0: ([], {1: obj}, obj),
  "columns": [obj, [True, 2.0]],
}
assert fresh.empty(None) == {}
assert fresh.nothing(None) is None
assert fresh.inline(obj) == [obj, True, 2, {}, []]
assert fresh.expanded(lambda *a, **k: (a, k)) == (
  ([], 0, "w"), {"empty": {}, "n": 3, "words": ["v", None]},
)
assert fresh.annotated(obj) == [
  {"value": 1, "label": "a", "x": obj},
  {"x": [obj, None], "label": [], "n": 2},
  {},
]
assert fresh.contracts(obj) == [([], obj), {1: "a", 2: [], 3: obj}, 0, obj]

seen = []

def record(x):
  seen.append(x)
  return x

def unused(*args):
  raise AssertionError("unexpected call")

assert fresh.events(lambda x: x, record) == {0: 4, 2: 3}
assert seen == [0, 1, 2, 3, 0, 4]
seen.clear()
assert fresh.interrupted(unused, record) == 7
assert seen == [1]
seen.clear()
assert fresh.bad_key(unused, record) is True
assert seen == [0]

shared = []

def edit(values, fields, named):
  assert values[2] is fields[2] is named["obj"] is obj
  assert type(values) is list and type(named) is dict
  shared.append(values[1] is fields[1] is named["d"])
  for xs, d in [values[:2], fields[:2], (named["xs"], named["d"])]:
    xs.append(10)
    d["n"] += 1

assert fresh.aliases(edit, obj) == ([1, 2], 6)
assert shared == [True, False]

def edit_stored(values, named):
  left, right = values[0], named["rows"][0]
  assert left[1] is right[1]
  assert left[2] is right[2] is obj
  for xs, d, _ in [left, right]:
    xs.append(10)
    d["n"] += 1

assert fresh.stored_fields(edit_stored, obj) == ([1, 2], 5)

def change_types(xs, tags, data, view, live):
  xs.append("three")
  tags.add("five")
  data[0] = 0
  view[0] = 0
  live.append("kept")

live = []
result = fresh.protect_storage(change_types, live)
assert result == ([1, 2], {3, 4}, bytearray(b"abc"), ["kept"])
assert result[3] is live
