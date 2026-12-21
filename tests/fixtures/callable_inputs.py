"""Check Python input callables, defaults and captures on both hosts."""

import gc
from inspect import signature
from pathlib import Path
import sys
import weakref

sys.path.insert(0, ".")
import callable_inputs as api


def reject(f, *args, **kwargs):
  try:
    f(*args, **kwargs)
  except TypeError:
    return
  raise AssertionError((f, args))


class Step:
  @property
  def __signature__(self):
    raise AssertionError("unexpected introspection")

  def __call__(self, n):
    return n + 1


step = Step()
assert not api.callable()
assert api.unused(step)
assert api.invoke(n=41, step=step) == 42
assert api.invoke(abs, -2**81) == 2**81
assert api.local(21) == 42
assert api.apply(step, lambda n: -n) == (2, -2, 4)
assert api.transform([1, 2, 3], {1: 11, 2: 12, 3: 13}.__getitem__) == [11, 12, 13]
assert api.transform([], lambda: None) == []
assert api.invoke(lambda n: api.invoke(step, n), 41) == 42
assert api.wrap(lambda n: n, 2**32 + 13) == 13
try:
  api.wrap(lambda n: 2**31, 0)
except OverflowError:
  pass
else:
  raise AssertionError("accepted an out-of-range callback result")
assert api.exact(lambda: False) is False
assert api.discard(lambda: "ignored") is None
for bad in (None, 1, ..., (), (abs,), [step], (step, 42)):
  reject(api.unused, bad)
reject(api.invoke, lambda: 1, 2)
reject(api.invoke, lambda n: False, 2)
reject(api.exact, lambda: 1)
reject(api.transform, [1, 2], lambda n: n if n == 1 else None)
reject(api.apply, step, second=False)
reject(api.prepare, lambda: 2, before=step)
assert signature(api.prepare).parameters["step"].default is ...
assert api.compute(step, (39, 2)) == 42

events = []
before = lambda: events.append("before") or 10
reject(api.prepare, before, step=None)
reject(api.prepare, before, step=step, m=True)
assert events == []
assert api.prepare(before) == 11
assert api.prepare(before, step=..., m=12) == 12
assert api.prepare(before, step=lambda n: events.append(n) or n * 4) == 40
assert events == ["before", "before", "before", 10]

row = iter([step, before])
reject(api.consume, row, step=1)
assert next(row) is step
row = iter([step, before])
first, last = api.consume(row, step=lambda value: value)
assert first is step and last is before and next(row, None) is None
del first, last, row

item = Path("run")
assert api.call(lambda x: x, step) is step
assert api.optional(lambda x: x, item) is item
assert api.optional(lambda x: x, None) is None
reject(api.optional, lambda _: 2, None)
original = {"batch": [(2, item)]}
saved = api.snapshot(lambda: original)
original["batch"].clear()
assert saved == {"batch": [(2, item)]} and saved["batch"][0][1] is item

failure = ValueError("from caller")


def broken(n):
  raise failure


try:
  api.invoke(broken, 7)
except ValueError as error:
  assert error is failure
else:
  raise AssertionError("missing callback exception")
assert api.recover(broken) == -1
assert api.recover(lambda _: None) == -1

ref = weakref.ref(step)
callback = api.save(step, 2)
del bad, step
gc.collect()
assert ref() is not None and callback(39) == 42
reject(callback, False)
del callback
gc.collect()
assert ref() is None
