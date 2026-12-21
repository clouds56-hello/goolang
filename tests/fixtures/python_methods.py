from collections import UserDict
from inspect import signature
import gc
import pickle
import sys
import weakref


def rejects(call, expected=TypeError):
  try:
    call()
  except expected as error:
    return error
  raise AssertionError(f"expected {expected.__name__}")


assert ops.forward.__name__ == "forward"
assert str(signature(ops.forward)) == "(self, x)"
assert str(signature(Layer.forward)) == "(self, x)"
assert str(signature(layer.forward)) == "(x)"
assert layer.forward.__name__ == "forward"
assert layer.forward.__self__ is layer
assert layer.forward.__func__ is Layer.forward
assert ops.forward(self=layer, x=3) == 7
assert ops.normal(layer, 3) == ops.indirect(layer, 3) == 7
rejects(lambda: ops.forward(3))
rejects(lambda: layer.forward())
rejects(lambda: layer.forward(1, 2))
rejects(lambda: layer.forward(1, x=2))
rejects(lambda: layer.forward(self=layer, x=3))
rejects(lambda: layer.forward(y=4))

layer.unbound = ops.forward
rejects(lambda: layer.unbound(3))
assert layer.unbound(layer, 3) == 7
del layer.unbound
saved = layer.forward
layer.forward = lambda x: x
assert layer.forward(3) == 3 and saved(3) == 7
del layer.forward
assert pickle.loads(pickle.dumps(layer.forward))(3) == 7
assert pickle.loads(pickle.dumps(ops.plain)) is ops.plain


class Tools:
  apply = staticmethod(ops.forward)
  plain = staticmethod(ops.plain)


assert Tools().apply(layer, 4) == 9 and Tools().plain(1) == 2


class Counts(UserDict):
  increase = ops.increase
  identity = ops.identity
  select = ops.select
  dispatch = ops.dispatch

  def next_step(self):
    steps.append(self)
    return self["step"]

  def current(self):
    return self["current"]


counts = Counts(count=10, step=2, current=object())
other = Counts(count=0, step=4, current=object())
steps = []
assert counts.identity() is counts
assert counts.select() is counts["current"]
assert counts.select(value=other) is other
assert tuple(signature(counts.increase).parameters) == ("step",)
assert signature(counts.increase).parameters["step"].default is ...
assert counts.increase() == 12 and steps == [counts]
counts["step"] = 3
assert counts.increase() == 13 and steps == [counts, counts]
assert counts.increase(step=1) == 11 and len(steps) == 2
assert str(rejects(lambda: counts.increase(-1), ValueError)) == "negative step"
rejects(lambda: counts.increase("1"))
rejects(lambda: ops.increase(layer))
assert len(steps) == 2

# Cross the same native module twice with two different receivers.
counts.callback = lambda arg: other.increase() + arg
assert counts.dispatch(10) == 14
assert steps[-1] is other
failure = LookupError("original failure")


def fail(arg):
  assert counts.identity() is counts
  raise failure


counts.callback = fail
assert rejects(lambda: counts.dispatch(10), LookupError) is failure
failure.__traceback__ = None
counts.callback = lambda x: x
assert counts.dispatch(other) is other


def retained():
  receiver = Counts()
  return weakref.ref(receiver), receiver.identity


reference, bound = retained()
gc.collect()
assert reference() is not None
assert bound() is reference()
del bound
gc.collect()
assert reference() is None

# An instance can store its own method without leaking the cycle.
cycle = Counts()
cycle.bound = cycle.identity
ref = weakref.ref(cycle)
del cycle
gc.collect()
assert ref() is None


def detached_method():
  # A second module from the same file has its own imports.
  del sys.modules["ops"]
  try:
    import ops as fresh
    assert fresh is not ops

    class Detached(Base):
      forward = fresh.forward

    return weakref.ref(fresh), Detached(1).forward
  finally:
    sys.modules["ops"] = ops


module, held = detached_method()
gc.collect()
assert held(3) == 7
del held
gc.collect()
assert module() is None
assert layer.forward(3) == 7
