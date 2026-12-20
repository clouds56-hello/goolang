"""Test Python temporaries, including reentry during finalization."""

from pathlib import Path
from statistics import median
import sys
from time import perf_counter
import weakref

profile = len(sys.argv) == 2
sys.path.insert(0, sys.argv[1] if profile else str(Path.cwd()))
import pressure


class Item:
  def __init__(self, tag):
    self.tag = tag

  def next(self):
    return self

  def read(self):
    return self.tag


def missing():
  raise LookupError("expected")


def check(name, run, expected):
  live = weakref.WeakSet()
  counts = []
  finalized = []

  def release(index):
    # A finalizer can allocate and catch a nested failure in the same module.
    if index % 31 == 0:
      assert pressure.consume(Item, 100, True) == 4950
      try:
        pressure.call(missing)
      except LookupError:
        pass
      else:
        raise AssertionError("lost nested exception")
    finalized.append(index)

  def make(index):
    item = Item(index)
    live.add(item)
    counts.append(len(live))
    weakref.finalize(item, release, index)
    return item

  assert run(make) == expected
  assert not live and sorted(finalized) == list(range(300))
  if profile:
    times = []
    for _ in range(7):
      start = perf_counter()
      assert run(Item) == expected
      times.append((perf_counter() - start) * 1000)
    print(name, "max live", max(counts), "median ms", round(median(times), 3))
  else:
    assert max(counts) <= 2, (name, max(counts))


def retaining(make):
  saved = [Item(i) for i in range(201)]
  total, kept, recovered, capture = pressure.retaining(make, saved.__getitem__, missing)
  assert kept == saved[:200] and recovered is saved[200] and capture() is recovered
  return total


total = sum(range(300))
check("direct", lambda make: pressure.consume(make, 300, True), total)
check("methods", lambda make: pressure.consume(make, 300, False), 2 * total)
check("200 objects", retaining, 2 * total)
check("20000 tuples", lambda make: pressure.wide(make, 300), 2 * total + 20000)
