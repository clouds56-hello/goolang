"""Local signature declarations describe actual Python dispatch."""

from pathlib import Path
import sys
from types import ModuleType

events = []
support = ModuleType("pyi_support")
sys.modules[support.__name__] = support


class Tensor:
  def __init__(self, n):
    self.n = n

  def item(self):
    return self.n

  def copy(self):
    return self


class Layer:
  def __init__(self, in_features, out_features, **kwargs):
    events.append((in_features, out_features, kwargs))

  def forward(self, input):
    return Tensor(input.n + 1)

  def __call__(self, input):
    return Tensor(input.n * 3)

  @property
  def score(self):
    events.append("read")

    def run(a, **kwargs):
      events.append(tuple(kwargs))
      return a + sum(kwargs.values())

    return run

  def dynamic(self):
    return Tensor(0)

  def select(self, columns, limit=10, *, order=None, key):
    assert columns == ["x", "y"] and limit == 10
    assert key["empty"] == [] and order == 1
    return key["value"]

  def __getitem__(self, key):
    assert key == ("x", 1)
    return Tensor(17)


support.Tensor = Tensor
support.Layer = Layer
support.adjust = lambda value, amount=11: Tensor(value.n + amount)
support.offset = support.adjust
support.rows = lambda value: {"items": [value]}
support.trace = lambda value: events.append(value) or 7
sys.path.insert(0, str(Path.cwd()))
import pyi_calls as api


def reject(fn, *args):
  try:
    fn(*args)
  except TypeError:
    return
  raise AssertionError((fn, args))


assert api.infer(4) == ("layer", "tensor", "tensor", 7, 12, "unknown")
assert events == [(3, 2, {})]
x = Tensor(5)
assert api.chain(x) == 7
assert events[-1] == (3, 1, {"bias": False})
reject(api.chain, 8)
layer = Layer(3, 4)
assert api.invoke(layer, x).n == 15
assert api.predict(layer, x).n == 6
assert api.alias(x) == 24
assert api.shadow(lambda s: s.upper()) == "HELLO"
assert api.indexed(x) == 7
assert api.saved(layer).__self__ is layer
assert not hasattr(layer, "apply")
assert api.discard(layer) is None and events[-1] is layer
events.clear()


def fetch(name):
  events.append(name)
  return len(events)


assert api.order(layer, fetch) == 9
assert events == ["read", "a", "c", "b", ("c", "b")]
assert api.expanded(layer, [9], {"c": 10}) == 20
events.clear()
assert api.flexible(layer, x, fetch) is x
assert events == [1]
reject(api.flexible, layer, "wrong", lambda _: 1)
assert api.by_key(layer).n == 17
assert api.recovery(layer, x)
layer.forward = lambda input: "wrong"
reject(api.predict, layer, x)
assert not api.recovery(layer, x)
layer.forward = lambda input: 1 / 0
assert not api.recovery(layer, x)
layer.forward = lambda input: input
assert api.predict(layer, x) is x
reject(api.unsafe_result, Tensor(True))
support.rows = lambda value: {"items": [5]}
reject(api.indexed, x)
