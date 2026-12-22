"""Compare references, including hostile truth/equality and separate wrappers."""

from contextlib import suppress
import gc
from pathlib import Path
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import identity as api


class Sentinel:
  def __eq__(self, other):
    raise AssertionError("equality ran during identity")

  def __ne__(self, other):
    raise AssertionError("inequality ran during identity")

  def __bool__(self):
    raise AssertionError("truth testing ran during identity")


class List(list):
  pass


def compare(x, y):
  assert api.same(x, y) is (x is y)
  assert api.different(x, y) is (x is not y)
  assert api.shadow(x, y) == (x is y, x is not y)
  assert api.change(x, y) == (x is y, True)
  assert api.inferred(x, y) == (11 if x is y else 12)
  assert api.members(x, y) == (x is not None, x is not None and x is y, False)


first = Sentinel()
other = Sentinel()
values = [None, True, False, 1, 0, [], {}, List(), (1,), list, type, int, first, other]
for i in range(32):
  for x in values:
    compare(x, x)
    compare(x, other)
    assert api.flags(x) == [x is None, x is not None, x is True, x is False,
      x is not True, x is not False]
    assert api.types(x) == [type(x) is int, type(x) is bool, type(x) is list,
      type(x) is not dict, type(x) is type]
    assert api.optional(x) is (x is not None)
    assert api.optional(x, False) is False
    assert api.selected(x) is (x is int)
    assert api.wrapped(x) == (1, 1 if x is None else 3)
    for flag in (True, False):
      assert api.singleton(x, flag) == (x is flag, x is None)
for obj in values:
  check = api.filter(obj, lambda arg: arg)
  assert check(obj) is (obj is not None)
  assert check(object()) is False
assert not api.filter(None, lambda arg: 1 / 0)(None)
compare([], [])
compare(int("123456"), int("123456"))
assert api.repeated(dict(token=first))
# The parameter shadows the block import in its scope.
assert api.scoped(first, first) == (True, True, True)
assert api.scoped(list, first) == (False, False, False)


class Changing:
  def __getitem__(self, key):
    assert key == "token"
    return Sentinel()


assert not api.repeated(Changing())
assert not api.short(None, first)
seen = []


def reenter():
  seen.append("call")
  assert api.same(first, first)
  gc.collect()
  return first


assert api.short(reenter, first)
assert seen == ["call"]
assert api.method(type("Source", (), {"check": staticmethod(reenter)})(), first)
assert seen == ["call", "call"]


class Failure(Exception):
  pass


exception = Failure("interrupted")


def fail():
  raise exception


try:
  api.short(fail, first)
except Failure as caught:
  assert caught is exception
else:
  raise AssertionError("expected failure before identity")
exception.__traceback__ = None
assert not api.guarded(suppress(Failure), fail)
assert api.guarded(suppress(Failure), lambda: None)


def capture():
  value = Sentinel()
  ref = weakref.ref(value)
  saved = api.captured(value)
  del value
  gc.collect()
  assert ref() is not None
  assert saved(ref()) is True and saved(other) is False
  return ref


refs = [capture() for _ in range(8)]
gc.collect()
assert all(ref() is None for ref in refs)


# Properties, item access and calls evaluate their operands in order.
events = []


class Owner:
  def __init__(self, name, value):
    self.name = name
    self.value = value

  @property
  def weight(self):
    events.append(self.name)
    return self.value


assert api.fields(Owner("a", first), Owner("b", other)) == (False, True)
assert events == ["a", "b", "a", "b"]
events.clear()
assert api.calls(lambda: events.append("left"), lambda: events.append("right"))
assert events == ["left", "right"]
events.clear()
for x, y in [(first, first), (first, other), (None, first), (True, False)]:
  box = {"token": y}
  assert api.retained(x, y) is (x is y)
  assert api.narrowed(x, box) == (x is y, False)
  assert api.lookup(box, "token", x) is (x is y)
  assert api.default_lookup(x, box) is (x is y)
  assert api.default_lookup(x, {}, True)
  assert api.choices(x, lambda: y, fail, True) is (x is y)
  assert api.choices(x, fail, lambda: x, False)
  assert not api.exit_right(x, True)
  assert api.exit_right(x, False)
  assert api.exits(x)
  assert api.right_singletons(x, 3, 8, 1) == (x is True, x is not False, x is None)
  assert api.right_singletons(x, 8, 8, 2) == (x is False, x is not True, x is None)
  inside = api.use_slot(box)
  assert inside(x) is (x is y)
  box["token"] = x
  assert inside(x)
assert not api.short_right(None, fail)
assert api.short_right(first, lambda: first)
assert not api.guarded_right(suppress(Failure), first, fail)
for calls, order in [
  ((fail, lambda: events.append("right")), []),
  ((lambda: events.append("left"), fail), ["left"]),
]:
  events.clear()
  try:
    api.calls(*calls)
  except Failure as caught:
    assert caught is exception and events == order
  else:
    raise AssertionError("missing identity operand failure")
  exception.__traceback__ = None
try:
  api.lookup([], 7, None)
except IndexError:
  pass
else:
  raise AssertionError("missing index failure")
