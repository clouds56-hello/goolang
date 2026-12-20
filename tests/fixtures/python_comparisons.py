"""Exercise Python rich comparisons without implicitly testing a result."""

from contextlib import suppress
import gc
import operator
from pathlib import Path
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import comparisons as api


class Result:
  def __bool__(self):
    raise AssertionError("unexpected truth conversion")

  def read(self):
    return self


class Operand:
  def __init__(self, name="left"):
    self.name = name


class Derived(Operand):
  pass


def comparison(name):
  def apply(self, other):
    events.append((self.name, name, other))
    return result
  return apply


def fail(kind, function, *args):
  try:
    function(*args)
  except kind as error:
    return error
  raise AssertionError(f"expected {kind}")


events = []
result = Result()
left, right = Operand(), Operand("right")
child = Derived("child")
for name, reverse in [("eq", "eq"), ("ne", "ne"), ("lt", "gt"), ("le", "ge"),
  ("gt", "lt"), ("ge", "le")]:
  for method in {name, reverse}:
    setattr(Operand, f"__{method}__", comparison(method))
  compare = getattr(api, name)
  for _ in range(40):
    events.clear()
    assert compare(left, right) is result
    assert events == [("left", name, right)]
    events.clear()
    assert compare(left, child) is result
    assert events == [("child", reverse, left)]
    events.clear()
    assert compare(13, left) is result
    assert events == [("left", reverse, 13)]
    assert compare(2, 3) is getattr(operator, name)(2, 3)
  assert compare(left, left) is result

events.clear()
assert api.same(left) is result
assert api.through_method(left, right) is result
assert api.static_call() == 17
assert api.default_mask(left) is result
assert api.default_mask(left, None) is None
assert api.captured(left)(right) is result
assert api.alias(left, right) is result
assert [event[1] for event in events] == ["eq", "eq", "ne", "eq", "lt"]
assert events[-1][2] is right
events.clear()
assert all(item is result for item in api.scalars(left))
assert [(name, value) for _, name, value in events] == [
  ("eq", None), ("ne", None), ("eq", False), ("ne", True), ("eq", 8), ("gt", 9),
  ("le", 123456789123456789), ("le", -0.25), ("gt", "text"), ("gt", b"\0"), ("eq", 1j),
]
events.clear()


def lookup(key):
  events.append(key)
  return left if key == "left" else right


assert api.order(lookup) is result
assert events == ["left", "right", ("left", "ge", right)]
events.clear()
assert api.early(lookup) is right and events == ["left", "early"]


assert api.inferred(left, right) == (13, 12, 13, 13, 13)
assert api.nested(left, right) is result
assert api.returned(lambda: True, lambda: right) is right
assert api.returned(iter([False, left]).__next__, lambda: right) is result


class NoValue:
  def __eq__(self, other):
    return None


assert api.same(NoValue()) is None
assert api.captured(NoValue())(right) is None


class Fallback:
  def __eq__(self, other):
    return NotImplemented

  __lt__ = __eq__


a, b = Fallback(), Fallback()
assert api.eq(a, b) is False and api.ne(a, b) is True
assert api.same(a) is True
assert api.lt(a, right) is result
fail(TypeError, api.lt, a, b)
failure = LookupError("comparison interrupted")


class Broken:
  def __lt__(self, other):
    assert api.eq(1, 2) is False
    gc.collect()
    raise failure


assert fail(LookupError, api.lt, Broken(), 3) is failure
assert api.guarded(suppress(LookupError), Broken())
failure.__traceback__ = None


class Reentrant:
  def __ge__(self, other):
    assert api.eq(1, 1) is True
    gc.collect()
    return other


def cycle():
  refs = []

  def value(key):
    item = Reentrant() if key == "left" else Result()
    refs.append(weakref.ref(item))
    return item

  saved = api.order(value)
  gc.collect()
  assert refs[1]() is saved
  return refs


refs = [ref for _ in range(12) for ref in cycle()]
gc.collect()
assert all(ref() is None for ref in refs)
