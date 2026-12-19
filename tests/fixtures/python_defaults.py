"""Run the same per-call default tests against both CPython targets."""

import gc
from inspect import signature
from pathlib import Path
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import schedule as api


def reject(call):
  try:
    call()
  except TypeError:
    return
  raise AssertionError("expected TypeError")


assert str(signature(api.token_budget)) == "(rows, context=Ellipsis, steps=Ellipsis)"
assert str(signature(api.point)) == "(_arg0, /, pair=Ellipsis, offset=Ellipsis)"
assert str(signature(api.span)) == "(_arg0, /, length=Ellipsis)"
assert str(signature(api.unchanged)) == "(input)"
assert api.annotated() == 42
assert api.Ellipsis() == 7
assert api.limit() == 16
assert api.limit(8) == 24
assert api.limit(end=20) == 20
assert api.limit(..., 5) == 5
assert api.limit(3, ...) == 19
assert api.wrapped(x=2**32 + 10) == 11
assert api.span((99, 2**85)) == 2**85 - 99
assert api.point(0) == 6
assert api.point(1, pair=(10, 5)) == 20
assert api.point(2, offset=5) == 12
assert api.middle("a🍊b", start=1) == "🍊b"
assert api.middle("sample", count=3) == "sam"
assert api.escaped(**{"class": "a"}) == "a"
assert api.escaped(城市="北京") == "北京"
assert api.token_budget(4, ..., 8) == 2048
args = signature(api.token_budget).bind(rows=4, steps=8)
args.apply_defaults()
assert api.token_budget(*args.args, **args.kwargs) == 2048
assert api.unchanged(input=12) == 12
reject(lambda: api.unchanged())
reject(lambda: api.unchanged(...))
reject(lambda: api.point(pair=(1, 2)))
reject(lambda: api.token_budget(steps=3))
reject(lambda: api.token_budget(...))
reject(lambda: api.limit(1, 2, 3))
reject(lambda: api.limit(start=None))
reject(lambda: api.limit(..., start=1))
reject(lambda: api.limit(other=12))
callback = api.saved()
assert callback(5, 6) == 6
reject(lambda: callback(1))
assert api.wide() == 300
assert api.wide(p299=42) == 42
assert api.wide(8, p256=0) == 43
reject(lambda: api.wide(p287=""))
left = api.buffer()
right = api.buffer()
assert left == right == b"goo" and left is not right
left[0] = 120
assert api.buffer() == right == b"goo"


class Item:
  def __eq__(self, other):
    raise AssertionError("default markers compare by identity")


obj = Item()
assert api.preserve(...) is ...
assert api.preserve(None) is None
assert api.preserve(obj) is obj
assert api.preserve(None, replacement=obj) is obj
assert api.preserve(obj, ...) is obj
assert api.preserve(obj, None) is None
events = []


def record(name, value):
  events.append(name)
  return value


for args in [{}, {"unknown": ...}, {"last": True}, {"middle": 1.0}]:
  if not args:
    reject(lambda: api.collect(first=...))
  else:
    reject(lambda: api.collect(record, **args))
reject(lambda: api.collect(record, 2, first=...))
assert events == []
assert api.collect(record, last=record("input", 2)) == 342
assert events == ["input", "first", "middle", "body"]
events.clear()
assert api.collect(record, 5, last=9) == 569
assert events == ["middle", "body"]
events.clear()
assert api.collect(record, 2, 4, 5) == 245
assert events == ["body"]
events.clear()


def fail(name, value):
  events.append(name)
  if name == "middle":
    raise failure
  return value


failure = LookupError("initializer")
try:
  api.collect(fail)
except LookupError as error:
  assert error is failure
else:
  raise AssertionError("initializer exception swallowed")
assert events == ["first", "middle"]
events.clear()
assert api.collect(record) == 347
assert events == ["first", "middle", "last", "body"]


def lifetime(interrupt):
  refs = []

  def create(n, *prev):
    gc.collect()
    assert api.limit(n) == n + 16
    assert [ref() is item for ref, item in zip(refs, prev, strict=True)] == [True] * len(prev)
    if n == interrupt:
      raise ValueError("interrupted")
    if n == 3:
      return prev[-1]
    value = Item()
    refs.append(weakref.ref(value))
    return value

  try:
    result = api.temporary(create)
    assert not interrupt and result is refs[-1]()
  except ValueError as error:
    assert interrupt and str(error) == "interrupted"
  return refs


for interrupt in [0, 2, 3] * 3:
  refs = lifetime(interrupt)
  gc.collect()
  assert refs and all(ref() is None for ref in refs)
