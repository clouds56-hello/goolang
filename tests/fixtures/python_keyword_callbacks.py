"""Use retained Goo functions just like Python positional-or-keyword callables."""

import gc
import inspect
from pathlib import Path
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import callback_names as api


def rejected(call):
  try:
    call()
  except TypeError:
    return
  raise AssertionError("expected TypeError")


def signature(fn, text):
  actual = str(inspect.signature(fn))
  assert actual == text, (actual, text)


score = api.score(3)
subtract = api.subtract()
legacy = api.legacy()
signature(score, "(value, scale)")
signature(subtract, "(left, right)")
assert score(2, 4) == score(2, scale=4) == score(scale=4, value=2) == 11
assert subtract(right=5, left=6) == 1
assert legacy(6, 5) == 1
rejected(lambda: legacy(left=6, right=5))
rejected(lambda: subtract(1))
rejected(lambda: subtract(value=6, scale=5))
rejected(lambda: score(left=6, right=5))
rejected(lambda: score(scale=5))
rejected(lambda: score(7, value=2))
rejected(lambda: score(7, 2, 3))
rejected(lambda: score(7, 2, scale=3))
rejected(lambda: score(7, scale=True))
rejected(lambda: score(7, scale=4, _closure=8))
for label in ["", "scalE", "scale\0extra", "scale\ud800", "κ", 123]:
  rejected(lambda: score(2, **{label: 4}))


class Label(str):
  def __str__(self):
    gc.collect()
    assert score(scale=2, value=8) == 19
    return super().__str__()


assert score(3, **{Label("scale"): 4}) == 15
rejected(lambda: score(2, **{Label("other"): 5}))
rejected(lambda: score(2, **{Label("value"): 5}))
assert score(7, 3) == 24
calls = []


def mark(n):
  calls.append(n)
  return n


bound = api.bound(lambda: mark(8))
signature(bound, "(amount, count)")
assert bound(count=mark(4), amount=mark(3)) == 20
assert bound(0, count=9) == 8
rejected(lambda: bound(self=0, amount=2, count=3))
assert calls == [8, 4, 3]
assert api.alias()(start=9, delta=3) == 6
assert api.specialized()(item=2**150) == 2**150
mixed = api.mixed()
signature(mixed, "(a, _arg1_, _arg2, /, _arg1, z)")
assert mixed(1, 0, (2, 3), z=4, _arg1=5) == 15
rejected(lambda: mixed(1, 0, _arg2=(2, 3), z=4, _arg1=5))
rejected(lambda: mixed(1, 0, (2, 3), a=7, _arg1=4, z=5))
assert api.named_pair()(weight=3, pair=(7, 4)) == 9
rejected(lambda: api.named_pair()(x=5, weight=3))
hidden = api.hidden()
signature(hidden, "(_closure, _closure_)")
assert hidden(_closure_=3, _closure=10) == 7
assert api.unicode()(café="好", 城市="你") == "你好"
assert api.reserved()(**{"class": 2, "module": 8}) == 10
assert api.empty()() == 42
rejected(lambda: api.empty()(unknown=3))

track = api.track(calls.append)
rejected(lambda: track(tag="bad", values=[1, True]))
rejected(lambda: track(tag="bad", wrong=1))
try:
  track(values=[], tag="empty")
except ValueError as error:
  assert str(error) == "missing values"
else:
  raise AssertionError("expected checked error")
assert track(tag="good", values=[1, 2]) == [1, 2]
assert calls == [8, 4, 3, "empty", "good"]
failure = RuntimeError("callback error")
first = api.try_item(failure)
for fn in (first, api.invoke(lambda *, item: first(items=item))):
  try:
    fn([])
  except RuntimeError as error:
    assert error is failure
  else:
    raise AssertionError("lost exception")
  assert fn([None]) is None
assert api.invoke(api.specialized())(item=9) == 9
assert first(items=[calls]) is calls


class Owner:
  pass


def retain():
  owner = Owner()
  return weakref.ref(owner), api.retain(owner)


ref, callback = retain()
gc.collect()
assert ref() is not None
assert callback(value=None) == (ref(), None)
ref().cycle = callback
del callback
gc.collect()
assert ref() is None
print(sys.version.split()[0], api.__file__, "named callbacks passed")
