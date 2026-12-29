import pickle
import sys
from collections import UserList
from concurrent.futures import ThreadPoolExecutor
from inspect import signature

sys.path.insert(0, ".")
import subclasses as api
from subclasses import Bag, Counter


class Parent:
  def __init__(self):
    self.initialized = True

  def label(self):
    return "parent"


class Child(Counter, Parent):
  def add(self, step=1):
    return super().add(2 * step)


class Wrong(Counter):
  def add(self, step):
    return "wrong"


class Failed(Counter):
  def add(self, step):
    raise failure


assert Counter is api.counter_class() is api.counter_class()
assert Counter.__module__ == "subclasses"
assert Counter.__name__ == Counter.__qualname__ == "Counter"
assert not any(hasattr(api, name) for name in ("add", "init", "Hidden"))
assert issubclass(Bag, UserList)
assert Bag([2, 3]).data == [2, 3]
assert api.hidden().reveal(Counter) is Counter
assert api.Choice(True).read() == "one" and api.Choice(False).read() == 1
choice = api.Choice(False)
assert choice.cache() is None
choice.cached = first_value = object()
assert choice.cache() is first_value

first, second = api.make(3), Counter()
assert type(first) is type(second) is Counter
assert api.as_base(first) is first
assert api.classify(first) == "counter" and api.classify(Bag()) == "base"
assert first.add.__self__ is first
assert tuple(signature(Counter).parameters) == ("value",)
assert tuple(signature(first.add).parameters) == ("step",)
assert api.call(first, 2) == 5 and first.add() == 6 and second.value == 0
assert first.reset() is None and first.value == 6
first.reset(to=7)
assert Counter.add(first, step=2) == 9
assert api.checked(first, 1) == 10 and first.ensure(2) == 11
assert api.count(pickle.loads(pickle.dumps(first))) == 11

child = Child(value=3)
assert child.initialized and child.parent() == "parent"
assert api.classify(child) == "counter"
assert api.call(child, 5) == 13
with ThreadPoolExecutor(max_workers=2) as pool:
  assert list(pool.map(api.make, range(4)))[3].value == 3

failure = KeyError("callback")
try:
  api.call(Failed(), 1)
except KeyError as error:
  assert error is failure
else:
  raise AssertionError("expected the original exception")

for call, message in [
  (lambda: api.checked(first, None), "n is None"),
  (lambda: first.ensure(-1), "negative step"),
]:
  try:
    call()
  except ValueError as error:
    assert str(error) == message
  else:
    raise AssertionError(message)

second.value = "changed by Python"
for call in [
  lambda: Counter(value=False),
  lambda: Counter(0, value=1),
  lambda: Counter(unknown=2),
  lambda: first.add(step="1"),
  lambda: Counter.add(object()),
  lambda: api.count(second),
  lambda: api.call(Bag(), 1),
  lambda: api.call(Wrong(), 1),
]:
  try:
    call()
  except TypeError:
    pass
  else:
    raise AssertionError("expected the Python boundary to check the call")
assert api.count(first) == 11
