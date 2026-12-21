import sys

sys.path.insert(0, ".")
import advanced as ops


class Values(list):
  pass


class Number:
  def __init__(self, value):
    self.value = value

  def __add__(self, other):
    return self.value, other

  def __radd__(self, other):
    return other, self.value


class Broken:
  def __add__(self, other):
    raise error


error = RuntimeError("from __add__")
live = Values([object()])
number = Number(live)
callback = ops.as_callback()
for add in (ops.add, callback):
  assert add(2**100, -7) == 2**100 - 7
  assert add(True, 2.25) == 3.25
  assert add(1j, 3) == 3 + 1j
  assert add("he", "llo") == "hello"
  assert add([1], [2]) == [1, 2]
  assert add(number, 42)[0] is live
  assert add(42, number)[1] is live
  try:
    add(Broken(), None)
  except RuntimeError as caught:
    assert caught is error
  else:
    raise AssertionError("lost the exception from __add__")
  assert add(3, 4) == 7

assert ops.saved(number) == (2, live)
assert ops.named(live)(a=number)[1] is live
owned = ops.owned_default()
assert owned() == [1, 2, "three"]
assert owned(item=live) is live
assert ops.method("ha") == ("haha", "haha")
assert ops.again(17, 4) == 21
assert ops.choose(live, True) is live
assert ops.choose(live, False) == 7
assert ops.select(live) is live
assert ops.select(None) == "missing"
assert ops.exit_loop(live, True) is live
assert ops.exit_loop(live, False) == 3
assert ops.generic(live) == 5
assert ops.early(live, True) is None
assert ops.early(live, False) is live
assert ops.typed_reference(live) is live
applied, supplied, saved, direct, boxed = ops.callbacks(live)
assert applied is supplied is saved[0] is direct[0] is live
assert boxed == [1, 2]

for repeat in (ops.repeat, ops.mixed()):
  for invalid in (True, "2", 2.0):
    try:
      repeat("go", invalid)
    except TypeError:
      pass
    else:
      raise AssertionError("expected an exact integer")
  assert repeat("ok", 2) == "okok"

assert ops.increment(7) == 8
assert ops.increment("ab", by="c") == "abc"
assert ops.earlier(live) is live
assert ops.earlier(1, live) is live
default, result = ops.defaults(live)
assert default is live and result == 3
order = []


def record(n):
  order.append(n)
  return str(n)


assert ops.source_order(record) == "12"
assert order == [2, 1]
assert ops.forwarded(live) is live
assert ops.append(live, number) is None
assert live[-1] is number
data = {}
assert ops.put(data, number, live) is data
assert data[number] is live


def edit(group):
  rows, nums, buf, view, raw, maybe = group
  assert rows["values"][0] is live
  rows["values"].append(42)
  nums.add("x")
  buf[0] = 0
  assert not view.readonly and raw.readonly
  view[0] = 0
  maybe.clear()


rows, nums, buf, view, raw, maybe = ops.snapshot(live, edit)
assert len(rows["values"]) == 1 and rows["values"][0] is live
assert nums == {1, 2}
assert buf == b"abc" and view == raw == b"bc"
assert not view.readonly and raw.readonly
assert maybe == [3, 4]
assert ops.boxed(live) == (
  live, None, True, -2, 1.25, 3 + 2j, "茶", b"bytes",
  range(7, -1, -2), frozenset([3, 4]), 9876543210987654321098765432109876543210,
)
