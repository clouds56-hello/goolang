from functools import wraps
from inspect import signature
import sys
from types import ModuleType, SimpleNamespace

sys.path.insert(0, ".")
wrappers = sys.modules["wrappers"] = ModuleType("wrappers")
events = []


def decorate(name):
  def wrap(fn):
    assert not isinstance(fn, staticmethod)
    events.append((name, fn.__name__))

    @wraps(fn)
    def wrapped(*args, **kwargs):
      events.append(name)
      return fn(*args, **kwargs)

    return wrapped
  return wrap


failure = RuntimeError("broken decorator")


def fail(fn):
  raise failure


wrappers.inner = fail
wrappers.outer = decorate("outer")
try:
  import python_static
except RuntimeError as error:
  assert error is failure
else:
  raise AssertionError("expected the decorator exception during import")

wrappers.inner = decorate("inner")
import python_static as api
from python_static import Calc

assert events == [("inner", "adjust"), ("outer", "adjust"), ("inner", "bound")]
events.clear()
obj = Calc()
assert isinstance(vars(Calc)["adjust"], staticmethod)
assert api.function() is Calc.adjust is obj.adjust
assert tuple(signature(obj.adjust).parameters) == ("n",)
assert tuple(signature(Calc.zero).parameters) == ()
assert Calc.adjust() == 2 and events == ["outer", "inner"]
assert obj.bound(n=3) == 4
assert events[-3:] == ["inner", "outer", "inner"]
assert obj.zero() == api.zero() == 0
assert api.by_class(2) == 3 and api.by_path(3) == 4 and api.by_instance(obj) == 2
assert api.checked(2) == 3
assert api.shadow(SimpleNamespace(adjust=str.upper)) == "TEXT"

# Goo reads the current descriptor and checks the replacement's result.
Calc.adjust = staticmethod(lambda n=8: 2 * n)
assert api.by_instance(obj) == 16
assert api.by_class(3) == api.by_path(3) == 6
Calc.adjust = staticmethod(lambda n=8: "bad")
for call in [lambda: api.by_class(4), lambda: api.by_path(4), lambda: api.by_instance(obj)]:
  try:
    call()
  except TypeError:
    pass
  else:
    raise AssertionError("expected a checked static method result")
