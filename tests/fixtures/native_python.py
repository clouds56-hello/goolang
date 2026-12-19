"""Objects used by the native Python interop tests."""

import os
from pathlib import Path
import weakref

events = []
live = weakref.WeakSet()
marker = Path(os.environ["GOO_TEST_MARKER"])
marker.write_text("loaded", encoding="utf-8")


class Token:
  def __init__(self):
    live.add(self)

  @property
  def apply(self):
    events.append("lookup")

    def result(*args, **kwargs):
      assert args[0] is self
      assert list(kwargs) == ["y", "x"]
      assert all(value is self for value in kwargs.values())
      return self

    return result

  def record(self, name):
    events.append(name)
    return self


def verify(keep, nested, buffers, sets, sequence, scalar):
  assert len(live) < 200, len(live)
  assert nested["left"][0] is keep
  assert nested["left"][1] is keep
  raw, writable, a, b = buffers
  assert type(raw) is bytes and raw == b"abc"
  assert type(writable) is bytearray and writable == raw
  assert a.readonly and not b.readonly
  assert bytes(a) == bytes(b) == b"bc"
  assert sets == ({1, 2}, frozenset({3, 4}))
  assert isinstance(sets[1], frozenset)
  assert sequence == range(7, -1, -2)
  assert scalar == (None, True, -2, 1.25, 3 + 2j, "茶\0🫖")
  assert events == ["lookup", "first", "second", "third", "saved"]
  return keep


def echo(value):
  return value


def change(items):
  items.append(7)
  return items
