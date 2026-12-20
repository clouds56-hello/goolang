"""Saved Python callables have a stable identity and checked Goo ABI."""

from collections import UserList
import gc
from pathlib import Path
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import python_callable as api


def reject(fn, *args, error=TypeError):
  try:
    fn(*args)
  except error:
    return
  raise AssertionError((fn, args))


events = []


class Model:
  @property
  def forward(self):
    events.append("read")
    return self.add

  def add(self, value):
    events.append(value)
    return value + 1

  def change(self):
    events.append("change")
    self.add = lambda n: n * 10


class Layer(UserList):
  def __call__(self, n):
    return self[0] + n


model = Model()
assert api.can_call(model.add)
assert not api.can_call(model)
assert events == []
reject(api.unused, 7)
reject(api.callback, "not callable")
assert api.lookup(model) == [2, 3, 4]
assert events == ["read", "change", 1, 2, 3]
assert api.invoke(model.add) == 410
assert api.instance(Layer([1])) == 42
assert api.independent(lambda x: 2 * x, lambda x: x + 8) == (2, 10, 6)
assert api.binary(lambda a, b: a + b) == 42
assert api.recover(lambda n: n + 1) == 42
for bad in [5, lambda: 0, lambda n: True, lambda n: 1 / 0]:
  assert api.recover(bad) == -1
reject(api.invoke, lambda n: "42")
reject(api.invoke, lambda n: 1 / 0, error=ZeroDivisionError)

item = Path("checkpoint")
assert api.identity(lambda p: p, item) is item
reject(api.identity, lambda p: str(p), item)
source = {"batch": [(9, item)]}
copy = api.snapshot(lambda n: source, 2)
source["batch"].clear()
assert copy == {"batch": [(9, item)]}
assert copy["batch"][0][1] is item
reject(api.snapshot, lambda n: {"batch": [(n, 5)]}, 3)
assert api.discard(lambda: events.append("done") or 7) is None
assert events[-1] == "done"

layer = Layer([2])
ref = weakref.ref(layer)
callback = api.callback(layer)
del layer
gc.collect()
assert ref() is not None
assert callback(40) == 42
reject(callback, True)
bad = api.callback(lambda n: False)
reject(bad, 4)
