"""Exercise Python numeric dispatch and operand lifetimes from Goo."""

from contextlib import suppress
import gc
import operator
from pathlib import Path
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import arithmetic as api

methods = [
  ("add", "add"), ("sub", "sub"), ("mul", "mul"),
  ("divide", "truediv"), ("rem", "mod"), ("power", "pow"),
  ("shl", "lshift"), ("shr", "rshift"), ("bit_and", "and"),
  ("bit_or", "or"), ("bit_xor", "xor"),
]


def raises_same(target, call, *args):
  try:
    call(*args)
  except BaseException as exc:
    assert target is exc, (exc, target)
    return
  raise AssertionError("missing exception")


class Marker:
  def __bool__(self):
    raise AssertionError("converted result to bool")

  def __eq__(self, other):
    raise AssertionError("compared opaque values")


marker = Marker()
events = []
for name, slot in methods:
  operation = getattr(operator, slot + "_" if slot in ("and", "or") else slot)
  function = getattr(api, name)
  for a, b in [(7, 2), (-13, 3), (2, 37), (2**80, 2)]:
    value = function(a, b)
    expected = operation(a, b)
    assert type(value) is type(expected) and value == expected, (name, a, b, value, expected)

  def decline(self, other):
    events.append("left")
    return NotImplemented

  def reflected(self, other):
    events.append("reflected")
    return marker

  events.clear()
  left = type("Left", (), {f"__{slot}__": decline})
  right = type("Right", (), {f"__r{slot}__": reflected})
  assert function(left(), right()) is marker
  assert events == ["left", "reflected"]
  events.clear()
  derived = type("Derived", (left,), {f"__r{slot}__": reflected})
  assert function(left(), derived()) is marker
  assert events == ["reflected"]

assert api.add("a", "b") == "ab" and api.mul([1], 2) == [1, 1]
assert api.divide(3, 2) == 1.5 and api.power(2, -1) == 0.5
assert api.negate(2**99) == -(2**99) and api.invert(2**99) == ~(2**99)
assert api.arithmetic(3) == ((3 - 2**31) * 2 - 1) / 4.5
assert api.protocol(5) == 15 and api.in_macro(2, 3) == 9.0
assert api.stack(range(6), 0) == -55
for call, args, kind in [
  (api.divide, (1, 0), ZeroDivisionError), (api.power, (0, -1), ZeroDivisionError),
  (api.shl, (1, -1), ValueError), (api.negate, (None,), TypeError),
  (api.add, (object(), Marker()), TypeError),
]:
  try:
    call(*args)
  except kind:
    pass
  else:
    raise AssertionError((call, args))


class Receiver:
  def __add__(self, value):
    return value

  def __neg__(self):
    return self

  def __invert__(self):
    return None

  def __iadd__(self, value):
    raise AssertionError("in-place dispatch")


x = Receiver()
assert api.invert(x) is None and api.negate(x) is x
scalars = [True, -2, 123456789012345678901234567890, 1.25, 1j, "海\0", b"\xff\0", None]
for actual, expected in zip(api.mixed(x), scalars, strict=True):
  assert type(actual) is type(expected) and actual == expected
assert api.reflected(3) == [5, -1, 6, 2 / 3, 2, 8, 16, 0, 2, 3, 1]
before, after = api.compound(x, marker)
assert before is x and after is marker
original = [x]
assert api.in_list(original, marker)[0] is marker and original[0] is x
value, later = api.rebind(5, marker)
assert value == 6 and later is marker
assert api.skip(x, marker) is marker


class Recursive:
  def __add__(self, other):
    events.append("add")
    gc.collect()
    assert api.sub(9, 5) == 4
    return other

  def __mul__(self, other):
    raise failure


def effect(name, value):
  def produce():
    events.append(name)
    if isinstance(value, BaseException):
      raise value
    return value
  return produce


events.clear()
failure = LookupError("failed operation")
left = effect("left", Recursive())
right = effect("right", marker)
assert api.ordered(left, right) is marker
assert events == ["left", "right", "add"]
events.clear()
bad = effect("bad", failure)
raises_same(failure, api.ordered, bad, right)
raises_same(failure, api.ordered, left, bad)
assert events == ["bad", "left", "bad"]
raises_same(failure, api.mul, Recursive(), marker)
assert api.inside(suppress(LookupError), Recursive(), marker) == 0
assert api.inside(suppress(LookupError), 3, 4) == 12
raises_same(failure, api.inside, suppress(ValueError), Recursive(), marker)


class Chain:
  def __neg__(self):
    return self

  def __invert__(self):
    return self

  def sum(self):
    return marker

  def __mul__(self, n):
    assert n == 2
    return self

  def __radd__(self, n):
    assert n == 7
    return marker

  def run(self, item):
    return item


chain = Chain()
assert api.apply(chain, lambda: 7) is marker
assert api.method(chain) is chain
assert api.summed(chain) is marker
assert api.inverted(chain) is marker
callbacks = api.capture(iter([3, 4]))
gc.collect()
assert [f(6) for f in callbacks] == [18, 20]


def release():
  row = Receiver()
  result = api.capture([row])[0]
  assert result(5) == 10
  row.result = result
  previous = Recursive()
  error = LookupError()
  with suppress(LookupError):
    api.ordered(lambda: previous, effect("error", error))
  return weakref.ref(row), weakref.ref(previous)


refs = [ref for _ in range(8) for ref in release()]
gc.collect()
assert all(ref() is None for ref in refs)


class Operands:
  def __add__(self, value):
    return value

  def __radd__(self, value):
    return value

  def __rsub__(self, value):
    events.append("sub")
    return value

  def __mul__(self, value):
    return value

  def __or__(self, value):
    return value

  def __eq__(self, value):
    return value

  def __gt__(self, value):
    return value

  def __contains__(self, value):
    events.append("contains")
    return value

operands = Operands()
assert api.operations(operands, marker) == (
  [marker, 1, []], [], (1, 2), {"key": marker, "n": 3},
  [1, 2.5], [marker, 2], True, True,
)

def observe(n):
  events.append(n)
  return n

def receiver():
  events.append("receiver")
  return operands

events.clear()
assert api.reflected_list(observe, receiver) == [1, 2, "item"]
assert events == [1, 2, "receiver", "sub"]
events.clear()
assert api.member_list(observe, receiver) is True
assert events == [1, 2, "receiver", "contains"]


class Edit:
  def __add__(self, payload):
    self.table, xs, obj = payload
    assert obj is marker
    self.table["a"] = 2
    xs.append("changed")
    return marker

  def __eq__(self, d):
    assert self.table is d
    d["a"] += 10
    return marker

  def __contains__(self, xs):
    assert xs == [1, 2]
    xs.append("changed")
    return True

assert api.stored_operands(Edit(), marker) == (marker, marker, True, [1, 2], 12)
