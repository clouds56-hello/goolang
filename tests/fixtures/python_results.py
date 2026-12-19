"""Check recoverable calls without relying on the layout of a Goo enum."""

import gc
import importlib.util
import sys
from types import ModuleType
import weakref


def call(value):
  if isinstance(value, BaseException):
    raise value
  return value


def before():
  raise LookupError("before")


lib = ModuleType("goo_result_test")
lib.call = call
lib.pair = lambda x, y: (x, y)
lib.before = before
sys.modules[lib.__name__] = lib
spec = importlib.util.spec_from_file_location("recovery", sys.argv[1])
api = importlib.util.module_from_spec(spec)
spec.loader.exec_module(api)

assert api.Exception == 42
token = object()
ok, item = api.probe(token)
assert ok and item is token
assert api.probe(None) == (True, None)
assert api.checked(-7) == (-7, -7)
assert isinstance(api.checked(True), TypeError)
assert isinstance(api.checked(2 ** 31), OverflowError)
assert isinstance(api.checked(-(2 ** 200)), OverflowError)
assert api.utf8("船") == ("船", "船")
assert isinstance(api.utf8("\ud800"), UnicodeEncodeError)
assert isinstance(api.utf8("x" * ((1 << 24) + 1)), OverflowError)
assert isinstance(api.lookup(), AttributeError)
assert api.results(None) == (True, True)
assert api.results(0) == (True, False)
assert api.results(ValueError()) == (False, False)
lib.call = 0
assert isinstance(api.probe(1)[1], TypeError)
lib.call = call

for default in [True, False]:
  try:
    api.before_call(default)
  except LookupError as error:
    assert str(error) == "before"
  else:
    raise AssertionError("caught an exception from outside the binding")


class BadRecord(ValueError):
  def __str__(self):
    raise AssertionError("unexpected formatting")


class Stop(BaseException):
  @property
  def __class__(self):
    return Exception


def trigger(value):
  raise value


lib.call = trigger
try:
  raise KeyError("outer")
except KeyError as outer:
  failure = BadRecord()
  failure.__cause__ = OSError("cause")
  ok, error = api.probe(failure)
  assert not ok and error is failure
  assert error.__context__ is outer
  assert error.__cause__.args == ("cause",)
  trace = error.__traceback__
  while trace.tb_next:
    trace = trace.tb_next
  assert trace.tb_frame.f_code is trigger.__code__
  assert sys.exception() is outer
  assert api.active(BadRecord()) == (False, outer)
  assert sys.exception() is outer
  lib.call = call
  assert api.active(123) == (True, outer)
  assert sys.exception() is outer
  try:
    api.unprotected(failure)
  except BadRecord as escaped:
    assert escaped is failure
  else:
    raise AssertionError("a direct binding must still raise")
assert sys.exception() is None


class Manager:
  def __init__(self):
    self.seen = []

  def __enter__(self):
    return self

  def __exit__(self, ty, exc, trace):
    assert sys.exception() is exc
    self.seen.append(exc)
    return True


manager = Manager()
assert api.inside(manager, token) == "ok"
assert api.inside(manager, BadRecord()) == "err"
assert manager.seen == [None, None]
group = ExceptionGroup("bad", [ValueError()])
assert api.probe(group) == (False, group)
for signal in [
  KeyboardInterrupt(), SystemExit(9), GeneratorExit(), Stop(),
  BaseExceptionGroup("mixed", [KeyboardInterrupt(), ValueError()]),
]:
  try:
    api.probe(signal)
  except BaseException as escaped:
    assert escaped is signal
  else:
    raise AssertionError(type(signal))
  assert api.inside(manager, signal) == "suppressed"
  assert manager.seen[-1] is signal
  assert api.probe(1) == (True, 1)
assert sys.exception() is None

# Reenter the module during an in-flight binding and exercise an inner
# failure that escapes its own extension scope.
def nested(value):
  if value == "inner":
    return api.probe(123)
  if value == "outer":
    return api.unprotected(failure)
  return call(value)


lib.call = nested
assert api.probe("inner") == (True, (True, 123))
assert api.probe("outer") == (False, failure)
assert api.active(0) == (True, None)
seen = []


def counted(value):
  seen.append(value)
  return call(value)


lib.call = counted
assert api.batch([token, failure, 3]) == (False, failure)
assert seen == [token, failure]
assert api.batch([0, 1]) == (True, [0, 1])


def rejected():
  value = BadRecord()
  ref = weakref.ref(value)
  ok, err = api.probe(value)
  assert not ok and err is value
  return ref


lib.call = call
refs = [rejected() for _ in range(1500)]
gc.collect()
assert not any(ref() is not None for ref in refs)
