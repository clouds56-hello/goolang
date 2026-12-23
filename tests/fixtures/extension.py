"""Check native extensions with a live CPython host and repeated failures."""

import gc
import importlib.util
import os
import sys
import types
import weakref
from concurrent.futures import ThreadPoolExecutor

fixture = types.ModuleType("goo_bridge_fixture")
sys.modules[fixture.__name__] = fixture
fixture.current = object()


def load():
  spec = importlib.util.spec_from_file_location("bridge", sys.argv[1])
  module = importlib.util.module_from_spec(spec)
  spec.loader.exec_module(module)
  return module


m = load()
os.environ["GOO_EXTENSION_SETTING"] = "设置"
assert m.process_inputs() == ([], "设置")
del os.environ["GOO_EXTENSION_SETTING"]
assert m.process_inputs() == ([], "unset")
one = fixture.current
fixture.current = object()
other = load()
assert m.token() is one and other.token() is fixture.current
assert m.TITLE == "bridge" and m.LIMIT == 12345678901234567890
value = object()
assert m.identity(value) is value
snapshot = [("echo", [value])]
copied = m.same(snapshot)
assert copied is not snapshot and copied[0][1] is not snapshot[0][1]
assert copied[0][1][0] is value
assert m.flip([True, False]) == [False, True]
assert m.collect(value) is value
args = (-(2**2048), 0.5 + 4j, 0.125, b"\xff\x00")
assert m.echo(*args) == args
data = bytearray(b"go")
assert m.grow(data) == bytearray(b"go\xff") and data == b"go"
assert bytes(m.view(b"xyz")) == b"yz"
assert m.counts(2**32 + 7) == {"n": 7}
assert m.every_other(5) == range(0, 5, 2)
assert m.unique([3, 1, 1]) == {1, 3}
assert m.text("雪\0🫖") == "雪\0🫖"
assert m.clear(data) is None and not data
assert m.visit(lambda xs, flag: xs[0] if flag else None, value) is value


def fail(error, fn, *args):
  try:
    fn(*args)
  except error:
    pass
  else:
    raise AssertionError((fn, error))
  assert m.divide(35, 5) == 7


class Payload:
  def __str__(self):
    raise ValueError("cannot stringify")


class Error(Exception):
  pass


original = Error("kept")


def raises(items, flag):
  assert flag and items[0] is value
  raise original


try:
  m.visit(raises, value)
except Error as error:
  assert error is original
  error.__traceback__ = None
else:
  raise AssertionError("lost exception")

fail(TypeError, m.divide, 1)
fail(TypeError, m.divide, True, 1)
fail(TypeError, m.flip, [True, 1])
fail(TypeError, m.same, [("ok", [value]), ("bad", 0)])
fail(ZeroDivisionError, m.divide, 1, 0)
fail(OverflowError, m.divide, -(2 ** 31), -1)
fail(IndexError, m.first, [])
assert m.visit(lambda xs, flag: m.identity(xs), value)[0] is value
assert m.visit(lambda xs, flag: other.identity(xs), value)[0] is value
assert m.visit(lambda xs, flag: other.token(), value) is fixture.current
assert m.token() is one
fail(IndexError, m.visit, lambda xs, flag: other.first([]), value)


def nested(items, flag):
  if len(items[0]) > 0:
    return m.visit(nested, items[0][1:])
  return m.token()


assert m.visit(nested, list(range(40))) is one
fail(RecursionError, m.visit, nested, list(range(2000)))
fail(UnicodeEncodeError, m.text, "\ud800")
assert m.first(list(range(30000))) == 0
live = weakref.WeakSet()
for i in range(2000):
  tmp = Payload()
  live.add(tmp)
  fn = m.collect if i % 100 == 0 else m.identity
  assert fn(tmp) is tmp
  fail(TypeError, m.same, [("ok", [tmp]), (None, [])])
  fail(ValueError, m.stringify, tmp)
  del tmp
gc.collect()
assert len(live) == 0, len(live)


def roundtrip(i):
  token = object()
  assert m.visit(lambda xs, flag: other.collect(xs[0]), token) is token
  return m.divide(i, 2)


with ThreadPoolExecutor(max_workers=4) as pool:
  assert list(pool.map(roundtrip, range(100))) == [i // 2 for i in range(100)]
