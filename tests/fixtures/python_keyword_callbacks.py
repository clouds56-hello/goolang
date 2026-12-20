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

# One shared adapter can serve many signatures and many distinct sets
# of defaults. The original full-arity callback must stay unchanged.
first, second = api.default_scale(1, 2), api.default_scale(10, 5)
signature(first, "(value, scale=2)")
signature(second, "(value, scale=5)")
signature(score, "(value, scale)")
assert first(4) == 9 and second(value=4) == 30
assert first(7, 5) == 36 and first(scale=5, value=7) == 36
rejected(lambda: score(1))
rejected(lambda: first())
rejected(lambda: first(scale=3))
rejected(lambda: first(2, 3, scale=4))
rejected(lambda: first(2, 3, 4))
rejected(lambda: first(2, bad=4))
rejected(lambda: first(2, True))
assert api.default_difference(7)(10) == 3
rejected(lambda: api.subtract()(10))
assert api.default_conditional(True)() == 34
assert api.default_conditional(False)() == 8
assert api.default_unicode()(城市="绿") == "绿茶"
signature(api.default_hidden(), "(_closure, _closure_=4)")
assert api.default_hidden()(_closure=7) == 3
prefix = api.default_prefix()
signature(prefix, "(a, _arg1_, _arg2, /, _arg1=2, z=8)")
assert prefix(1, 0, (4, 7)) == 22
assert prefix(1, 0, (4, 7), z=9) == 23
rejected(lambda: prefix(a=1, _arg1_=0, _arg2=(4, 7)))
pair = api.default_pair()
signature(pair, "(pair=(5, 2), weight=3)")
assert pair() == 9 and pair(weight=4) == 12 and pair((4, 7)) == -9
rejected(lambda: pair(pair=(True, 1)))

events = []


def next_value():
  events.append(len(events) + 1)
  return events[-1]


bound = api.default_bound(next_value)
signature(bound, "(amount=3, count=2)")
assert bound() == 7 and bound(5) == 11 and bound(count=8) == 25
assert events == [1, 2, 3]
events.clear()


def interrupt():
  if len(events) == 1:
    raise failure
  return next_value()


try:
  api.default_bound(interrupt)
except RuntimeError as error:
  assert error is failure
else:
  raise AssertionError("lost default failure")
assert events == [1]
mask = api.default_mask()
signature(mask, "(input_ids, attention_mask=None)")
assert mask(input_ids=7) == mask(7, None) == (7, None)
assert mask(7, ...) == (7, ...) and mask(7, attention_mask=False) == (7, False)
assert mask(7, attention_mask=mask) == (7, mask)
defaults = api.default_values()
args = inspect.signature(defaults).parameters
assert args["values"].default == [1, 2] and args["flag"].default is False
assert args["tag"].default == "Goo" and args["extra"].default == [4, 5]
extra = args["extra"].default
assert defaults()[3] is extra
extra.append(6)
assert defaults(tag="other") == ([1, 2], False, "other", [4, 5, 6])
assert api.default_values()()[3] == [4, 5]
args["values"].default.append(True)
rejected(lambda: defaults())
assert defaults(values=[7])[0] == [7]
events.clear()
observed = api.default_result(lambda x: events.append(x) or x, failure)
rejected(lambda: observed(accept=None))
assert not events and observed() == [] and observed([2]) == [2]
try:
  observed(accept=False)
except RuntimeError as error:
  assert error is failure
else:
  raise AssertionError("lost callback failure")
assert events == [[], [2]]


class Opaque:
  def __bool__(self):
    raise AssertionError("tested truth")

  def __eq__(self, other):
    raise AssertionError("compared defaults")

  def __repr__(self):
    raise AssertionError("formatted defaults")


def capture_cycle():
  owner, fallback = Owner(), Opaque()
  refs = weakref.ref(owner), weakref.ref(fallback)
  op = api.default_identity(owner, fallback)
  fallback.op = op
  assert inspect.signature(op).parameters["item"].default is fallback
  del owner, fallback
  gc.collect()
  assert op()[0] is refs[0]() and op()[1] is refs[1]()
  assert op(item=None)[1] is None and op(...)[1] is ...
  assert op(item=api.default_identity(op, op)())[1] == (op, op)
  return refs


alive = capture_cycle()
gc.collect()
assert all(ref() is None for ref in alive)
print(sys.version.split()[0], api.__file__, "named callbacks passed")
