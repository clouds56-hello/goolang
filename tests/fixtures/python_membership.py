"""Exercise Python membership without replacing special lookup or iteration."""

from contextlib import suppress
import gc
from pathlib import Path
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import membership as api


def fails(kind, operation, *args):
  try:
    operation(*args)
  except kind as error:
    return error
  raise AssertionError(f"expected {kind}")


def compare(key, source):
  expected = key in source
  assert api.member(key, source) is expected
  assert api.call(source, key) is expected
  assert api.absent(key, source) is (not expected)
  assert api.branch(key, source) == ("present" if expected else "missing")
  assert api.inferred(key, source) == ((11, 12) if expected else (12, 11))


for _ in range(40):
  for key in [1, "a", None, 2.0, 1j, "β"]:
    for source in [[1, 3], {"a": 1}, (None, 2), set(), range(2), frozenset([1j])]:
      compare(key, source)
  compare(0, b"\x00\xff")
  compare("aβ", "aaβ!")
assert api.check(dict(ids=[1, 2], mask=1))
assert not api.check(dict(ids=[1, 2], mask=1, error=None))
assert api.optional(dict(skip=None)) and not api.optional({}, False)
assert api.dynamic({(1, 2): None})
assert api.select([1, 3], iter([1, 2, 1, 3])) == [1, 1, 3]
assert api.missing({"ids": 1}, ["label", "ids", "mask"]) == ["label", "mask"]
assert api.alias(1, 1) and not api.alias(1, 2)
for operation in [api.member, api.absent]:
  for key, source in [([], {}), (2, 2), ("x", b"x"), (None, None), (1, "one")]:
    fails(TypeError, operation, key, source)
  fails(ValueError, operation, 256, b"abc")


class Recording:
  def __init__(self):
    self.seen = []

  def __contains__(self, key):
    self.seen.append(key)
    return len(self.seen) % 2


recorder = Recording()
expected = [None, False, True, 7, 123456789123456789, -0.25, "hello", b"\x00\xff", 1j]
assert api.scalars(recorder) == [i % 2 == 0 for i in range(len(expected))]
assert recorder.seen == expected and list(map(type, recorder.seen)) == list(map(type, expected))
recorder.seen.clear()
assert not api.check(recorder) and recorder.seen == ["ids", "mask"]


class Trap:
  def __eq__(self, other):
    raise AssertionError("unexpected comparison")


key = Trap()
compare(key, [key])
for operation in (api.member, api.absent):
  stream = iter([1, 3, 5, 7])
  assert operation(3, stream) is (operation is api.member)
  assert list(stream) == [5, 7]
  stream = iter([1, 2])
  assert operation(4, stream) is (operation is api.absent)
  assert not list(stream)


class Indexed:
  def __getitem__(self, index):
    events.append(index)
    return [2, 4, 5][index]


events = []
assert api.member(4, Indexed()) and events == [0, 1]
events.clear()
assert api.absent(6, Indexed()) and events == [0, 1, 2, 3]


class Verdict:
  def __bool__(self):
    events.append("truth")
    return True


class Custom:
  def __init__(self):
    self.__contains__ = lambda item: False

  def __contains__(self, item):
    assert item is key
    events.append("test")
    return Verdict()

  def contains(self, item):
    return item


def make(name):
  events.append(name)
  return key if name == "key" else Custom()


events.clear()
assert api.method(Custom(), key) is key and events == []
assert api.order(make) == (True, False, True)
assert events == ["key", "source", "test", "truth"] * 2 + ["source", "key", "test", "truth"]
events.clear()
assert api.left_exit(make) and events == ["left"]
events.clear()
assert api.right_exit(make) and events == ["key", "right"]


class Broken:
  def __init__(self, stage):
    self.stage = stage

  def __contains__(self, item):
    if self.stage == "lookup":
      raise problem
    return self

  def __bool__(self):
    raise problem


def broken_iter():
  yield 1
  raise problem


problem = LookupError("stop")
for stage in ("lookup", "truth", "iteration"):
  def broken():
    return broken_iter() if stage == "iteration" else Broken(stage)

  for operation in (api.member, api.absent, api.captured(broken())):
    args = (2,) if operation not in (api.member, api.absent) else (2, broken())
    assert fails(LookupError, operation, *args) is problem
    problem.__traceback__ = None
  assert api.guarded(suppress(LookupError), 2, broken())


def interrupted(name):
  events.append(name)
  raise problem


events.clear()
assert fails(LookupError, api.order, interrupted) is problem
assert events == ["key"]
problem.__traceback__ = None


class Reentrant:
  def __contains__(self, item):
    gc.collect()
    assert api.member(item, [item])
    return item is key


def cycle():
  owner = Reentrant()
  saved = api.captured(owner)
  ref = weakref.ref(owner)
  del owner
  gc.collect()
  assert ref() is not None
  assert saved(key) is True and saved(Trap()) is False
  return ref


refs = [cycle() for _ in range(8)]
gc.collect()
assert all(ref() is None for ref in refs)
