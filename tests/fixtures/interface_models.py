import gc
import sys
import weakref

sys.path.insert(0, ".")
import models
import client

assert not hasattr(client, "twice")
assert client.declared(models.Known(), 1) == 3
assert client.inherited(models.Inherited(), 2) == 4

class Override(models.Known):
  def forward(self, n):
    return n * 2

assert client.declared(Override(), 3) == 12

def fails(error, fn, *args):
  try:
    fn(*args)
  except error as e:
    return e
  raise AssertionError(f"expected {error}")

fails(TypeError, client.declared, object(), 2)
fails(AttributeError, client.run, object(), 2)
fails(TypeError, client.run, type("Bad", (), {"forward": 12})(), 2)
fails(TypeError, client.run, type("Bad", (), {"forward": lambda self: 1})(), 2)
assert not client.caught(object())
assert client.caught(models.Known())

class Dynamic:
  def __init__(self):
    self.log = []

  @property
  def forward(self):
    self.log.append("read")
    return self.apply

  def apply(self, x):
    self.log.append(x)
    return x + 10

  def reset(self):
    self.log.clear()
    return 123

m = Dynamic()
def make():
  m.log.append("make")
  return m

assert client.deferred(make, False) == 0
assert m.log == ["make"]
assert client.deferred(make, True) == 25
assert m.log == ["make", "make", "read", 5, "read", 15]
assert client.update(m) is None
assert not m.log

class Switch:
  def forward(self, value):
    self.forward = lambda x: x * 2
    return value + 1

assert client.run(Switch(), 4) == 10
m = Switch()
apply = client.later(m)
assert apply(1) == 2
assert apply(4) == 8
m.forward = lambda x: x
data = {"k": []}
assert client.preserve(m, data) is data
ref = weakref.ref(m)
del m
gc.collect()
assert ref() is not None and apply(3) == 3
del apply
gc.collect()
assert ref() is None

class Wrong(models.Known):
  def forward(self, value):
    return str(value)

for f in client.declared, client.run:
  error = fails(TypeError, f, Wrong(), 1)
  assert "forward" in str(error), error
assert not client.caught(Wrong())

failure = ValueError("from Python")
class Broken:
  @property
  def forward(self):
    raise failure

assert fails(ValueError, client.run, Broken(), 2) is failure
assert not client.caught(Broken())

original = Override()
for evaluate in client.evaluate_known, client.evaluate_dynamic:
  model, y = evaluate(original, 4)
  assert model is original and y == 8
  assert fails(TypeError, evaluate, Wrong(), 2)
assert client.score(original, iter([3, 5])) == 16
assert client.manual(original, iter([3, 5])) == 18
assert fails(ValueError, client.score, Broken(), iter([1, 3])) is failure
lazy = client.delayed(original)
assert lazy(3) == 6
original.forward = lambda x: x + 5
assert lazy(3) == 8
assert fails(ValueError, client.delayed(Broken()), 0) is failure
