"""The same Python keyword calls must work with .pyc and .so exports."""

import gc
import inspect
from pathlib import Path
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import exports as api


def rejected(call):
  try:
    call()
  except TypeError:
    return
  raise AssertionError("expected TypeError")


def signature(fn, text):
  actual = str(inspect.signature(fn))
  assert actual == text, (actual, text)


signature(api.coordinates, "(left, right, name)")
signature(api.outer, "(pair, shift)")
signature(api.partial, "(x, _arg1_, _arg2, /, _arg1, z)")
signature(api.positional, "(_arg0, /)")
signature(api.empty, "()")
signature(api.same, "(module, v0)")
signature(api.token_budget, "(rows, context, steps)")
assert not hasattr(api, "hidden") and api.empty() == 42
assert api.token_budget(8, steps=4, context=64) == 2048
rejected(lambda: api.token_budget(rows=8, context=64))
assert api.lookup(position=1, names=["x", "y"]) == "y"
assert api.outer(shift=3, pair=(9, 5)) == 7
assert api.partial(1, 99, (2, 3), z=4, _arg1=5) == 15
assert api.positional(12) == 1
assert api.same(v0=2, module=49) == 47
assert api.reserved(**{"module": 2, "class": 9}) == 7
assert api.unicode(café="好", 城市="你") == "你好"
assert api.coordinates(2**32 + 1, name="a", right=2**80) == (1, 2**80, "a")
assert api.coordinates(name="a", right=2, left=-9) == (-9, 2, "a")
assert api.coordinates(*[1, 2], **{"name": "a"}) == api.coordinates(1, 2, "a")
events = []


def mark(value):
  events.append(value)
  return value


assert api.coordinates(name=mark("a"), left=mark(1), right=mark(2)) == (1, 2, "a")
assert events == ["a", 1, 2]
rejected(lambda: api.coordinates(1, 2, name=3))
rejected(lambda: api.coordinates(1, right=True, name="x"))
rejected(lambda: api.coordinates("", 2, "x"))
rejected(lambda: api.outer(x=1, shift=2))
rejected(lambda: api.partial(1, 2, _arg2=(3, 4), _arg1=5, z=6))
rejected(lambda: api.positional(_arg0=2))
rejected(lambda: api.coordinates(1, 2, "n", name="x"))
rejected(lambda: api.coordinates(1, left=2, name="x"))
rejected(lambda: api.coordinates(1, 2, "a", 4, **{"other": 5}))
rejected(lambda: api.coordinates(name="x"))
for label in ["", "v0", "Obj", "obj\0extra", "obj\ud800", "κ", "obj "]:
  rejected(lambda: api.identity(**{label: None}))
rejected(lambda: api.identity(**{1: None}))
rejected(lambda: api.empty(other=1))
rejected(lambda: api.unicode(**{"城市": "x", "cafe\u0301": "y"}))
assert events == ["a", 1, 2]
callback = api.callback()
assert callback(12, 3) == 9
rejected(lambda: callback(left=12, right=3))
assert api.double(1.25) == 2.5
rejected(lambda: api.double(value=2.0))
assert api.output(out=events) is events


class Label(str):
  def __str__(self):
    gc.collect()
    assert api.identity(obj=self) is self
    return super().__str__()

  def __repr__(self):
    raise AssertionError("argument errors use the keyword's text")


assert api.identity(**{Label("obj"): events}) is events
rejected(lambda: api.coordinates(**{Label("other"): 4}))
rejected(lambda: api.coordinates(1, **{Label("left"): 5}))


class Value:
  pass


def lifetime():
  value = Value()
  ref = weakref.ref(value)
  for _ in range(120):
    assert api.identity(obj=value) is value
    assert api.invoke(visit=lambda v: api.identity(obj=v), item=value) is value
    rejected(lambda: api.invoke(mark, item=value, visit=mark))
    rejected(lambda: api.invoke(item=value, other=mark))
    rejected(lambda: api.coordinates(left=value, name="a", right=1))
  assert events == ["a", 1, 2]
  failure = ValueError("raised inside a named call")

  def fail(v):
    assert v is value
    raise failure

  try:
    api.invoke(item=value, visit=fail)
  except ValueError as error:
    assert error is failure
  else:
    raise AssertionError("lost Python exception")
  assert api.identity(obj=value) is value
  return ref


ref = lifetime()
gc.collect()
assert ref() is None
many = {f"p{i}": i for i in reversed(range(300))}
assert api.wide(**many) == 1 + 257 + 299
rejected(lambda: api.wide(4, **many))
del many["p0"]
assert api.wide(4, **many) == 1 + 257 + 299
rejected(lambda: api.wide(**many))
