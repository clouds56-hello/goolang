"""Exercise Goo's synchronous Python iterator boundary."""

from contextlib import suppress
import gc
from itertools import count
from pathlib import Path
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import loops as api


class Opaque:
  def __bool__(self):
    raise AssertionError("tested the truth of an item")

  def __eq__(self, _):
    raise AssertionError("compared a Python item")


class Source:
  def __init__(self, xs, error=None):
    self.xs = iter(xs)
    self.error = error

  def __iter__(self):
    events.append("iter")
    return self

  def __next__(self):
    events.append("next")
    try:
      return next(self.xs)
    except StopIteration:
      if self.error is not None:
        raise self.error
      raise

  def __len__(self):
    raise AssertionError("queried source length")

  def close(self):
    raise AssertionError("called close on the producer")


def raises_same(failure, call, *args):
  try:
    call(*args)
  except BaseException as error:
    assert error is failure, (error, failure)
    return
  raise AssertionError("expected failure")


marker = Opaque()
events = []
assert api.iter() == 3 and api.next() == 2 and api.object() == 1
assert api.take_first([], marker) is marker
assert api.take_first(count(), marker) == 0
assert api.take_first([None], marker) is None
items = [None, marker, [], object(), StopIteration("data")]
assert all(a is b for a, b in zip(api.collect(iter(items)), items, strict=True))
assert api.collect({"z": 2, "a": 4}) == ["z", "a"]
assert api.collect("海🦀") == ["海", "🦀"]
assert api.collect(b"\0a") == [0, 97]
assert api.nested([(0, False, None), (4, True, iter([-2, 3, 4]))]) == [(4, 3), (4, 4)]
assert api.rebind([1, 2], [3, 4]) == [1, 2, 3, 4]
assert api.expand([10, 20], 1) == [11, 21]
assert api.through_generic(iter([4, 5])) == [4, 5]


class Sequence:
  def __getitem__(self, i):
    return [3, 2, 1][i]


assert api.collect(Sequence()) == [3, 2, 1]
for make in (api.through_receiver, api.through_lexical):
  events.clear()
  assert make(lambda: events.append("make") or Source([11, 12])) == [11, 12]
  assert events == ["make", "iter", "next", "next", "next"]

events.clear()
source = Source([1, 2, 3, 4])
api.run(lambda: events.append("source") or source,
  lambda x: events.append(("accept", x)) or x != 1,
  lambda x: events.append(("visit", x)),
  lambda x: events.append(("stop", x)) or x == 3)
assert events == ["source", "iter", "next", ("accept", 1),
  "next", ("accept", 2), ("visit", 2), ("stop", 2),
  "next", ("accept", 3), ("visit", 3), ("stop", 3)]
assert api.take_first(source, None) == 4
assert events[-2:] == ["iter", "next"]
assert api.collect(source) == []
assert events[-2:] == ["iter", "next"]

rows = [iter([1, 0, 9]), iter([4, -1, 8]), iter([41])]
outer = iter(rows)
assert api.labels(outer) == [1, 4]
assert next(rows[0]) == 9 and next(rows[1]) == 8 and next(outer) is rows[2]
source = iter([1, -2, 3])
try:
  api.checked(source)
except ValueError as error:
  assert str(error) == "negative input"
else:
  raise AssertionError("negative value accepted")
assert next(source) == 3 and api.checked(source) == 0


class Bad:
  def __init__(self, error):
    self.error = error

  def __iter__(self):
    raise self.error


for error in (StopIteration("get"), LookupError("get")):
  raises_same(error, api.collect, Bad(error))
for source in (42, None, Opaque()):
  try:
    api.count(source)
  except TypeError:
    pass
  else:
    raise AssertionError("accepted noniterable")
failure = LookupError("producer")
raises_same(failure, api.collect, Source([1, 2], failure))
seen = []
assert api.context(suppress(LookupError), Source([marker], failure), seen.append) == 2
assert seen[0] is marker
assert api.context(suppress(LookupError), [None], seen.append) == 1
assert seen[-1] is None
raises_same(failure, api.context, suppress(TypeError), Source([], failure), seen.append)


def fail(item):
  raise item


for error in (StopIteration("body"), KeyError("body")):
  source = iter([error, marker])
  raises_same(error, api.run, lambda: source, lambda _: True, fail, lambda _: False)
  assert next(source) is marker

# Reenter this module in the middle of advancing a live generator.
callback = api.callback()


def generator():
  for i in range(4):
    gc.collect()
    assert api.count([1, 2]) == 2
    yield callback(iter([i, i + 1]))


assert api.collect(generator()) == [[0, 1], [1, 2], [2, 3], [3, 4]]
assert api.count(range(100_000)) == 100_000


def lifetime():
  item = Opaque()
  saved = api.capture(iter([item, None, marker]))
  gc.collect()
  assert saved[0]() is item and saved[1]() is None and saved[2]() is marker
  item.saved = saved[0]
  source = Source([item])
  assert api.count(source) == 1
  return weakref.ref(item), weakref.ref(source)


refs = [ref for _ in range(4) for ref in lifetime()]
gc.collect()
assert all(ref() is None for ref in refs)
