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

# A required nullable argument must still be supplied. A defaulted
# argument can be omitted, and explicit None suppresses its initializer.
assert api.run(None, 41) == 41
assert api.run(Step(), 41) == api.from_object(Step(), 41) == 42
reject(api.from_object, None, 41)
reject(api.from_object, lambda n: True, 41)
assert api.run(lambda n: api.run(abs, -n), 27) == 27
reject(api.run, n=41)
reject(api.run, ..., 41)
reject(api.run, lambda n: False, 41)
assert signature(api.maybe).parameters["step"].default is ...
events.clear()
for invalid in (False, 0, "x", [abs], (), (1, abs), (0, None)):
  reject(api.maybe, before, step=invalid)
reject(api.maybe, before, step=Step(), m=False)
assert events == []
assert api.maybe(before) == 20 and events == ["before"] * 2
assert api.maybe(before, n=32, step=...) == 42 and events == ["before"] * 3
assert api.maybe(before, n=42, step=None) == 42
assert api.maybe(before, 41, Step()) == 42
assert events == ["before"] * 3
assert api.maybe(before, step=None) == 10 and events == ["before"] * 4

row = iter([41, None])
reject(api.take, row, step=False)
assert next(row) == 41
assert api.take((41, None), step=Step()) == 42
assert api.take((41, None), None) == api.take((41, None)) == 41

assert api.retained()(42) == api.retained(None)(42) == 42
step = Step()
ref = weakref.ref(step)
callback = api.retained(step)
del step
gc.collect()
assert ref() is not None and callback(41) == 42
del callback
gc.collect()
assert ref() is None
try:
  api.maybe(before, 3, broken)
except ValueError as error:
  assert error is failure
else:
  raise AssertionError("lost an optional callback exception")
assert api.maybe(before, 3, abs) == 3
