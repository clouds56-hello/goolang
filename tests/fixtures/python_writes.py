"""Exercise live Python writes through both compiled module formats."""

from contextlib import suppress
import gc
from pathlib import Path
import sys
from types import ModuleType, SimpleNamespace
import weakref

sys.path.insert(0, str(Path.cwd()))
store = ModuleType("goo_store")
store.fields = {}
sys.modules["goo_store"] = store
import writes as api


class Box(dict):
  pass


class Target:
  def __init__(self, error=None):
    self.error = error

  @property
  def type(self):
    raise AssertionError("setter read the attribute first")

  @type.setter
  def type(self, value):
    events.append(("set", value))
    if self.error:
      raise self.error

  def __getitem__(self, key):
    raise AssertionError("setter read the key first")

  def __setitem__(self, key, value):
    events.append(("set", key, value))
    if self.error:
      raise self.error


def effect(name, value):
  def run():
    events.append(name)
    if isinstance(value, BaseException):
      raise value
    return value
  return run


def raises_same(failure, fn, *args):
  try:
    fn(*args)
  except BaseException as error:
    assert error is failure, (failure, error)
    return
  raise AssertionError("expected the original Python exception")


events = []
target = Target()
marker = Box()
key = Box()
request = effect("base", target)
index = effect("key", key)
rhs = effect("rhs", marker)
assert api.ordered(request, index, rhs) is None
assert events == ["base", "key", "rhs", ("set", key, marker)]
assert events[-1][1] is key and events[-1][2] is marker
events.clear()
api.property(request, rhs)
assert events == ["base", "rhs", ("set", marker)]
failure = LookupError("setter failed")
bad = effect("failure", failure)
for args, expected in [
  ((bad, index, rhs), ["failure"]),
  ((request, bad, rhs), ["base", "failure"]),
  ((request, index, bad), ["base", "key", "failure"]),
]:
  events.clear()
  raises_same(failure, api.ordered, *args)
  assert events == expected
events.clear()
assert api.exit_before_write(target, rhs) == 7 and not events
assert api.stop(target, True) == 9 and not events
assert api.stop(target, False) == 1 and events == [("set", "ok")]
events.clear()
broken = Target(failure)
raises_same(failure, api.attribute, broken, marker)
raises_same(failure, api.write, broken, key, marker)
assert events == [("set", marker), ("set", key, marker)]
assert api.in_context(suppress(LookupError), broken, marker) == 2
assert api.in_context(suppress(LookupError), target, marker) == 1
raises_same(failure, api.in_context, suppress(TypeError), broken, marker)
assert api.in_context(suppress(LookupError), target, marker) == 1

model = SimpleNamespace(
  param_groups=[{"lr": 1.0}],
  layers=[SimpleNamespace(weight=marker), SimpleNamespace()],
)
api.nested(model, 0.005)
assert model.layers[1].weight is marker and not model.layers[0].training
assert model.param_groups == [{"lr": 0.005}]
old, later = Box(), Box()
assert api.swap(old, later, marker) is later
assert old["original"] is marker and later == {"later": None}
assert api.rebind(old, later) is later and old.name == "original" and not hasattr(later, "name")
api.in_list([old, later], marker)
assert old.type is marker and later["field"] is marker
api.expand(old, later)
assert old.type is later and old["macro"] is later
api.write_imported(marker)
assert store.ready is True and store.fields["value"] is marker

values = {}
api.varied(values, marker)
assert values[1, "pair"] == {"x": [1, 2, 3]}
assert values[b"hello"] == (None, marker, 12345678901234567890)
assert values[b"hello"][1] is marker
assert type(values[True]) is bytearray and values[True] == b"goo"
assert values["cb"](41) == 42
row = [0, 1, 2, 3]
api.replace(row)
assert row == [0, 3, 5, 7, 3]
for obj, index, error in [([], 4, IndexError), ({}, [], TypeError), ((0,), 0, TypeError)]:
  try:
    api.write(obj, index, marker)
  except error:
    pass
  else:
    raise AssertionError("bad item assignment succeeded")


class Reentrant:
  def __setitem__(self, key, value):
    gc.collect()
    api.attribute(value, key)
    self.value = value


receiver = Reentrant()
api.write(receiver, key, marker)
assert receiver.value is marker and marker.type is key


def lifetime():
  box = Box()
  callback = api.capture(box)
  box.callback = callback
  value = Box()
  assert callback(value) is None
  assert box.last is value and box["seen"] is value
  for _ in range(20):
    with suppress(ValueError):
      api.write(Target(ValueError()), key, value)
    events.clear()
  return weakref.ref(box), weakref.ref(value)


refs = [ref for _ in range(4) for ref in lifetime()]
gc.collect()
assert all(ref() is None for ref in refs)
box = Box()
callback = api.capture(box)
del api
gc.collect()
callback(marker)
assert box.last is marker and box["seen"] is marker
