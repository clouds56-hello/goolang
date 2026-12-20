"""Check string-keyed records, retained callbacks and typed Python results."""

from collections import UserDict
from contextlib import suppress
import gc
import importlib.util
import sys
from types import ModuleType
import weakref


def read(value):
  if isinstance(value, BaseException):
    raise value
  return value


lib = ModuleType("goo_dictionaries")
lib.read = read
sys.modules[lib.__name__] = lib
spec = importlib.util.spec_from_file_location("records_api", sys.argv[1])
api = importlib.util.module_from_spec(spec)
spec.loader.exec_module(api)
bytecode = sys.argv[1].endswith(".pyc")


def fails(kind, f, *args):
  try:
    f(*args)
  except kind:
    return
  raise AssertionError((kind, f))


class Box:
  pass


class OtherDict(dict):
  def items(self):
    raise AssertionError("untrusted items()")


class OtherStr(str):
  armed = False

  def __hash__(self):
    assert not self.armed
    return super().__hash__()

  def __eq__(self, other):
    raise AssertionError("untrusted equality")


events = []
callback = api.observed(lambda: events.append(1))
marker = Box()
ids = [0, 1, -2**31]
data = bytearray(b"abc")
field = (ids, data, marker)
source = {"z": field, "a\x00海": field, "": field}
batch = [source, source]
for f in (api.records, api.read, api.recover, callback):
  result = f(batch)
  assert result == batch and list(result[0]) == ["z", "a\x00海", ""]
  assert result[0]["z"][2] is marker
  if bytecode and f is api.records:
    assert result is batch
  else:
    assert result is not batch and result[0] is not source
    assert result[0] is not result[1]
    result[0]["z"][0].clear()
    result[0]["z"][1].clear()
    assert result[0]["a\x00海"] == field and result[1] == source
    result[0].clear()
    assert result[1] == source and ids == [0, 1, -2**31] and data == b"abc"
assert events == [1]
assert api.read([{}]) == [{}] and api.records([]) == []
assert api.read([]) == []
empty = {}
assert api.nested(empty) == {} and (api.nested(empty) is empty) == bytecode
assert api.fields({"left": {"token": marker}})["left"]["token"] is marker
assert api.opaque({"ids": ids})["ids"] is ids

# Only the path to the wrapped value changes in a bytecode export.
wide = [2**31, 2**64 + 1, -(2**400) - 1]
other = {"keep": [1, 2]}
groups = {"one": [other, {"wide": wide, "same": ids}], "two": [other]}
actual = api.nested(groups)
assert actual["one"][1]["wide"] == [-2**31, 1, -1] and wide[0] == 2**31
assert actual is not groups and actual["one"] is not groups["one"]
if bytecode:
  assert actual["one"][0] is other and actual["two"] is groups["two"]
  assert actual["one"][1]["same"] is ids
else:
  assert actual["one"][0] is not other
fails(TypeError, api.nested, {"bad": [{"bad": [True]}]})
fails(TypeError, api.opaque, {1: marker})
fails(TypeError, api.fields, {"a": {1: marker}})

# The input dictionary is exact. The key is not. Looking up the
# key again would invoke its hash method, which must not run.
key = OtherStr("evil")
poison = {key: field}
key.armed = True
events.clear()
bad_rows = [
  OtherDict(source), UserDict(source), list(source.items()), poison, {None: field}, {2: field},
  {"a": field, "b": None}, {"a": field[:-1]}, {"a": ([True], data, marker)},
  {"a": (ids, bytes(data), marker)},
]
for row in bad_rows:
  for f in (api.records, api.read, callback):
    fails(TypeError, f, [source, row])
  assert isinstance(api.recover([row]), TypeError)
  fails(TypeError, api.check, lambda *args: events.append(args), row)
assert events == []
api.check(lambda *args: events.append(args), source)
assert events == [(), (None,)]
events.clear()
for f in (api.read, callback):
  fails(OverflowError, f, [{"x": (wide, data, marker), "y": False}])
  fails(TypeError, f, [{"x": False, "y": (wide, data, marker)}])
  fails(UnicodeEncodeError, f, [{"\udfff": field}])
assert events == []
fails(ValueError, callback, [])
assert callback(batch) == batch and events == [1, 1]
assert api.through([poison], suppress(TypeError)) == -1
assert api.through(batch, suppress(TypeError)) == 2
error = LookupError("same instance")
assert api.recover(error) is error

saved = api.snapshot(source)
result = saved()
assert result["left"] is not result["right"]
result["left"]["z"][0][0] = 9
result["left"]["a\x00海"][1][0] = 0
result["left"].clear()
assert result["right"] == source and saved() == {"left": source, "right": source}
assert saved()["left"]["z"][2] is marker


def lifetime():
  token = Box()
  row = {"ok": (ids, data, token)}
  for _ in range(20):
    for f in (api.records, api.read, callback):
      fails(TypeError, f, [row, {"bad": (["1"], data, token)}])
  token.call = api.snapshot(row)
  assert token.call()["right"]["ok"][2] is token
  return weakref.ref(token)


refs = [lifetime() for _ in range(4)]
gc.collect()
assert all(ref() is None for ref in refs)
large = {str(i): ([i], data, marker) for i in range(8192)}
for f in (api.records, api.read, callback):
  result = f([large])[0]
  assert list(result) == list(large) and result == large
del api
gc.collect()
assert callback(batch) == batch and saved()["right"]["z"][2] is marker
