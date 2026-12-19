"""Verify typed returns, exact type failures and live lookup on both hosts."""

import gc
import importlib.util
import sys
from types import ModuleType
import weakref

provider = ModuleType("goo_typed_test")
provider.identity = lambda x: x
provider.match = lambda x: x + "!"
provider.arguments = lambda *args: args
sys.modules[provider.__name__] = provider
spec = importlib.util.spec_from_file_location("bindings", sys.argv[1])
api = importlib.util.module_from_spec(spec)
spec.loader.exec_module(api)


def fails(kind, f, *args):
  try:
    f(*args)
  except kind as exc:
    return str(exc)
  raise AssertionError((kind, f))


assert api.forward() == ((2, "二"), True)
assert api.keyword("yes") == "yes!"
assert api.as_none(None) is None
assert api.as_flag(True) is True
assert api.as_flag(False) is False
assert api.as_integer(-(1 << 1000)) == -(1 << 1000)
assert api.as_float(2.5) == 2.5
assert api.as_complex(-1+7j) == -1+7j
assert api.as_text("水\0🌍") == "水\0🌍"
assert api.as_bytes(b"\0\xff") == b"\0\xff"
assert api.as_bytes(b"") == b""
data = bytearray(b"abc")
snapshot = api.as_array(data)
assert type(snapshot) is bytearray and snapshot == data and snapshot is not data
data[0] = 80
assert snapshot == b"abc"
assert api.as_object(data) is data
assert api.original(data) is data
assert api.coercion((1 << 32) + 5) == 5
assert api.coercion("7") == 7
assert api.as_small(-(1 << 31)) == -(1 << 31)
assert api.as_small((1 << 31) - 1) == (1 << 31) - 1
assert fails(TypeError, api.as_small, 7.0) == "provider::identity must return an exact Python int for Goo i32"
assert fails(TypeError, api.as_none, 0) == "provider::identity must return None"
for value in [1 << 31, -(1 << 31) - 1, 1 << 100, -(1 << 100)]:
  fails(OverflowError, api.as_small, value)


class Special(int):
  def __int__(self):
    raise AssertionError("implicit conversion")


class Impostor:
  @property
  def __class__(self):
    raise AssertionError("substituted class")

  def __str__(self):
    raise AssertionError("implicit string conversion")

  def __float__(self):
    raise AssertionError("implicit floating-point conversion")


for call, wrong in [
  (api.as_small, True), (api.as_integer, True), (api.as_flag, 1),
  (api.as_float, 1), (api.as_complex, 2.0), (api.as_text, b"hi"),
  (api.as_bytes, bytearray()), (api.as_array, bytes()), (api.as_none, False),
  (api.as_integer, Special(1)), (api.as_small, Special(1)),
  (api.as_text, Impostor()), (api.as_float, Impostor()),
]:
  assert "provider::identity" in fails(TypeError, call, wrong)
assert "missing" in fails(AttributeError, api.missing)
fails(UnicodeEncodeError, api.as_text, "\ud800")

limit = 1 << 24
for read, exact, more in [
  (api.as_bytes, b"x" * limit, b"x"),
  (api.as_array, bytearray(limit), b"x"),
  (api.as_text, "水" * (limit // 3) + "x", "x"),
]:
  assert read(exact) == exact
  fails(OverflowError, read, exact + more)
high = 1 << (8 * limit - 1)
for sign in [1, -1]:
  assert api.as_integer(sign * high) == sign * high
  fails(OverflowError, api.as_integer, sign * (high << 1))

events = []
provider.identity = lambda x: events.append(x) or 7
assert api.as_small(42) == 7
assert api.original(data) is data
assert api.ignore("discard") is None
assert events == [42, "discard"]
failure = LookupError("unchanged")


def broken(x):
  raise failure


provider.identity = broken
try:
  api.as_small(8)
except LookupError as exc:
  assert exc is failure
else:
  raise AssertionError("call error was suppressed")
provider.identity = 3
fails(TypeError, api.as_integer, 8)
provider.identity = lambda x: x
assert api.as_integer(9) == 9


def rejected():
  value = Impostor()
  ref = weakref.ref(value)
  fails(TypeError, api.as_integer, value)
  return ref


refs = [rejected() for _ in range(400)]
gc.collect()
assert not any(ref() is not None for ref in refs)
