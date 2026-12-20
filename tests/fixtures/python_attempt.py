"""Exercise Goo exception boundaries on both CPython hosts."""

from pathlib import Path
import sys
import traceback

sys.path.insert(0, str(Path.cwd()))
import attempt as api


def raised(error):
  def fail(*args, **kwargs):
    raise error

  return fail


def escapes(error, call):
  try:
    call()
  except BaseException as seen:
    assert seen is error
  else:
    raise AssertionError("expected an exception")


assert api.values(2**90)
assert api.message(lambda: 9) == "17"
assert api.message(raised(ValueError("bad input"))) == "bad input"
assert api.narrowed(lambda: 5) == 5
assert isinstance(api.narrowed(lambda: True), TypeError)
assert api.checked_inner(lambda: True) and not api.checked_inner(lambda: 5)
assert api.checked_inner(raised(KeyError("unknown")))
assert api.call(lambda: None) is None

events = []
marker = object()


def produce():
  events.append("factory")

  def run(x, *, delta):
    events.append((x, delta))
    return marker

  return run


assert api.factory(produce) is marker
assert events == ["factory", (4, 2)]
before = LookupError("before")
escapes(before, lambda: api.factory(raised(before)))
after = LookupError("after")
assert api.factory(lambda: raised(after)) is after


class Record:
  @property
  def default(self):
    raise after


assert api.field(Record()) is after
for run in (api.call, api.reenter):
  try:
    raise ArithmeticError("active")
  except ArithmeticError as current:
    error = UnicodeError("record")
    assert run(raised(error)) is error
    assert traceback.extract_tb(error.__traceback__)[-1].name == "fail"
    assert sys.exception() is current
  assert sys.exception() is None
  for exc in (KeyboardInterrupt(), SystemExit(9), BaseException()):
    escapes(exc, lambda: run(raised(exc)))
  assert run(lambda: marker) is marker


class Manager:
  def __init__(self, suppress=False, cleanup=None):
    self.suppress = suppress
    self.cleanup = cleanup
    self.exits = []

  def __enter__(self):
    return self

  def __exit__(self, cls, error, tb):
    self.exits.append(error)
    if self.cleanup is not None:
      raise self.cleanup
    return self.suppress


inner = Manager()
outer = Manager()
assert api.inside(inner, raised(after)) is after
assert inner.exits == [after]
assert api.outside(outer, raised(after)) is after
assert outer.exits == [None]
assert api.inside(Manager(True), raised(after)) == "suppressed"
cleanup = RuntimeError("cleanup")
assert api.inside(Manager(cleanup=cleanup), raised(after)) is cleanup
assert cleanup.__context__ is after
assert api.inside(Manager(cleanup=cleanup), lambda: marker) is cleanup
escapes(before, lambda: api.outside(Manager(cleanup=before), lambda: marker))
assert api.call(lambda: api.call(raised(after))) is after


def alternate(i):
  if i % 3:
    raise ValueError(i)
  return marker


assert api.several(alternate, 3000) == 2000
assert api.call(lambda: marker) is marker
