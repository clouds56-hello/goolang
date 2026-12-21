import sys
sys.path.insert(0, ".")

import api
import client
from boxes import Token


def rejects(call, *args, message=None):
  try:
    call(*args)
  except TypeError as error:
    if message:
      assert message in str(error), str(error)
    return
  raise AssertionError((call, args))


events = []
failure = RuntimeError("lookup stopped")


class Observed(dict):
  def __getitem__(self, key):
    events.append(key)
    return super().__getitem__(key)

  def __missing__(self, key):
    if key == "items":
      return 8
    if key == "count":
      raise failure
    raise KeyError(key)

  def __iter__(self):
    raise AssertionError("unexpected iteration")

  def items(self):
    raise AssertionError("unexpected items")


token = Token()
row = Observed(source="train", count=3, value=token, label=None, pair=("x", token))
for call in (client.direct, client.explicit, client.checked, client.callback(), client.maybe):
  assert call(row) is row
  empty = {}
  assert call(empty) is empty
  rejects(call, [("count", 1)])
assert client.maybe(None) is None
assert client.saved(lambda x: x, row) is row
rejects(client.saved, lambda x: 1, row)
assert events == []

assert client.fields(row) == ("TRAIN", 6, token)
assert events == ["source", "count", "value"]
assert client.pair(row) == ("x", token)
assert client.label(row) is None
row["label"] = "line"
assert client.label(row) == "line"
assert client.items(row) == 8
assert events[-4:] == ["pair", "label", "label", "items"]
try:
  client.tag(row)
except KeyError as error:
  assert error.args == ("tag",)
else:
  raise AssertionError("missing optional key was swallowed")
row["tag"] = None
rejects(client.tag, row, message='["tag"]')
row["tag"] = "ok"
assert client.tag(row) == "ok"
row["previous"] = row
row["meta"] = {"data-id": 5, "class": "DEV"}
assert client.meta(row) == (6, "dev")
assert events[-2:] == ["previous", "meta"]
data = api.Dataset()
data.current = row
assert client.attribute(data) == (row, 4)
assert client.names([row, {"source": "a"}]) == ["TRAIN", "A"]
stream = iter([row, 9])
assert client.first(stream) is row
rejects(client.first, stream)
assert client.first(iter([])) is None

events.clear()
assert client.from_call(lambda: events.append("receiver") or row) == 3
assert events == ["receiver", "count"]
code = [1]
row.update(codes=code, unknown=token)
assert client.mutable(row) is code and code == [7]
replacement = Token()
old, new = client.change(row, lambda: row.update(value=replacement))
assert old is token and new is replacement
events.clear()
client.write(row, token)
assert events == []
assert client.raw(row, "count") is token
assert events == ["count", "unknown", "count"]
rejects(client.from_call, lambda: row, message='fields.Row["count"]')
assert client.recover(row)
del row["count"]
try:
  client.from_call(lambda: row)
except RuntimeError as error:
  assert error is failure
else:
  raise AssertionError("lost the original exception")
assert client.recover(row)
try:
  client.fields({})
except KeyError as error:
  assert error.args == ("source",)
else:
  raise AssertionError("missing required key was swallowed")
rejects(client.pair, {"pair": ("a", 1)})
rejects(client.meta, {"previous": {"meta": []}})
rejects(client.label, {"label": 0})
