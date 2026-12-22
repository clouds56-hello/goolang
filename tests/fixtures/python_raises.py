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
assert api.advance(41) == 42
fail(lambda: api.advance(None), ValueError, "n is None")
assert api.code(3) == 3 and api.callback()(3) == 3
fail(lambda: api.code(-(2**90)), ValueError, -(2**90))
fail(lambda: api.callback()(-7), ValueError, -7)
fail(api.location, ValueError, ("file", 12))
assert fail(api.absent, ValueError).args == (None,)
assert api.domain(1) == 1
fail(lambda: api.domain(0), ValueError, "InputError::Missing")
message = 'InputError::Invalid(Position { row: -2, name: "tokens" })'
fail(lambda: api.domain(-2), ValueError, message)
fail(lambda: api.domain_callback()(-2), ValueError, message)
fail(api.problems, ValueError, '[Position { row: 7, name: "label" }]')
fail(api.opaque, ValueError, "Goo error of type Retry")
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


assert api.combined(7, lambda: 42) == 7
fail(lambda: api.combined(None, throws), ValueError, "value is None")
assert fail(lambda: api.combined(1, throws), Marker) is original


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


def check_order():
  events = []
  outer = sys.exception()
  foreign = ValueError("negative")
  later = Marker("later")

  def reader(value):
    def call():
      events.append("read")
      if value is None:
        raise foreign
      return value
    return call

  def notify():
    assert sys.exception() is outer
    events.append("finished")

  def interrupt():
    notify()
    raise later

  def apply(n):
    events.append(n)
    return n + 1

  def explain(message):
    assert sys.exception() is outer
    events.append(message)
    return "changed"

  class Suppress:
    def __enter__(self):
      events.append("enter")

    def __exit__(self, kind, error, trace):
      assert sys.exception() is (outer if error is None else error)
      events.append(("exit", error))
      return True

  assert api.delayed(reader(41), notify) == 42
  conflict = fail(lambda: api.delayed(reader(-1), notify), ValueError, "negative")
  assert conflict.__context__ is outer
  assert events == ["read", "finished"] * 2
  events.clear()
  assert fail(lambda: api.delayed(reader(None), notify), ValueError) is foreign
  assert events == ["read"]
  events.clear()
  assert fail(lambda: api.delayed(reader(-1), interrupt), Marker) is later
  assert later.__context__ is outer
  assert events == ["read", "finished"]
  events.clear()
  fail(lambda: api.managed(Suppress(), reader(-1), notify), ValueError, "negative")
  assert events == ["enter", "read", "finished", ("exit", None)]
  events.clear()
  assert api.managed(Suppress(), reader(None), notify) == -1
  assert events == ["enter", "read", ("exit", foreign)]
  events.clear()
  assert api.mapped(reader(41), apply) == 42
  fail(lambda: api.mapped(reader(-1), apply), ValueError, "negative")
  assert api.remapped(reader(4), explain) == 4
  fail(lambda: api.remapped(reader(-1), explain), ValueError, "changed")
  assert fail(lambda: api.remapped(reader(None), explain), ValueError) is foreign
  assert events == ["read", 41, "read", "read", "read", "negative", "read"]
  events.clear()
  api.discarded(reader(-1), notify)
  assert fail(lambda: api.discarded(reader(None), notify), ValueError) is foreign
  assert api.observed(reader(-1), events.append)
  assert not api.observed(reader(2), events.append)
  assert events == ["read", "finished", "read", "read", True, "read", False]
  assert sys.exception() is outer


check_order()
try:
  raise Marker("active")
except Marker:
  check_order()
