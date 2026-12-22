"""Run the same Result conversions through bytecode and a native module."""

from inspect import signature
import gc
from pathlib import Path
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import tokens as api


def fail(call, kind, message=None):
  try:
    call()
  except kind as error:
    if message is not None:
      assert error.args == (message,)
    return error
  raise AssertionError(f"missing {kind}")


assert str(signature(api.token_id)) == "(id, size=Ellipsis)"
assert api.ValueError == 2 and api.BaseException == 3 and api.issubclass() == 4
assert api.annotation() == 42 and api.internal()
assert api.advance_or_raise(41) == 42
fail(lambda: api.advance_or_raise(None), ValueError, "n is None")
data = object()
assert api.inferred(lambda: data) is data
fail(lambda: api.inferred(lambda: 1 / 0), ZeroDivisionError)
error = fail(lambda: api.label(v1="original"), ValueError, "original")
if api.__file__.endswith(".pyc"):
  names = api.label.__code__.co_varnames
  assert len(names) == len(set(names))
  frame = error.__traceback__
  while frame.tb_frame.f_code is not api.label.__code__:
    frame = frame.tb_next
  assert frame.tb_frame.f_locals["v1"] == "original"
assert api.checked(ok=True) is None
fail(lambda: api.checked(False), ValueError, "🦀\x00海")
assert api.batch(size=512) == ([300, 0], bytearray(b"abc"))
fail(lambda: api.batch(256), ValueError, "token 300 outside vocabulary of size 256")
assert api.token_id(2**80, 2**81) == 2**80
fail(lambda: api.token_id(True), TypeError)
fail(lambda: api.token_id(1, id=2), TypeError)


class Marker(Exception):
  pass


class Pretender:
  @property
  def __class__(self):
    return Marker


class Payload:
  pass


for value in [None, "error", Marker, ValueError, Pretender(), 42, object()]:
  fail(lambda: api.reject(value), TypeError)
for exc in [Marker(), ValueError("坏"), KeyboardInterrupt(), StopIteration(1)]:
  assert fail(lambda: api.reject(exc), type(exc)) is exc
  assert api.run(lambda: exc) is exc

original = Marker("keep me")


def nested():
  return api.checked(False)


def throws():
  raise original


def invoke():
  return api.run(throws)


assert fail(invoke, Marker) is original
assert fail(lambda: api.call(throws, ok=False), Marker) is original
assert fail(lambda: api.run(invoke), Marker) is original
trace = original.__traceback__
frames = []
while trace:
  frames.append(trace.tb_frame.f_code.co_name)
  trace = trace.tb_next
assert "throws" in frames and "invoke" in frames
fail(lambda: api.run(nested), ValueError, "🦀\x00海")
assert api.run(lambda: api.token_id(20)) == 20
assert api.call(throws, data=None) is None
seen = []


def prepare():
  item = Payload()
  seen.append(weakref.ref(item))
  return item


fail(lambda: api.call(prepare, ok=1), TypeError)
assert not seen
item = api.call(prepare)
assert item is seen[-1]()
del item
for _ in range(20):
  fail(lambda: api.call(prepare, ok=False), ValueError, "bad data")
gc.collect()
assert len(seen) == 21 and all(ref() is None for ref in seen)
assert api.run(lambda: 7) == 7
