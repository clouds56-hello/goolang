"""Multiple dispatch across live objects, erasure and caller annotations."""

from pathlib import Path
import sys
from types import ModuleType


class Tensor:
  def __init__(self, marker=False):
    self.marker = marker

  def label(self):
    return "method"


class Marker(type):
  def __instancecheck__(cls, obj):
    events.append("parameter")
    if obj is broken:
      raise LookupError("failed hook")
    return isinstance(obj, Tensor) and obj.marker

  def __subclasscheck__(cls, other):
    comparisons.append((other, cls))
    if fail_comparison:
      raise LookupError("failed comparison")
    return super().__subclasscheck__(other)


class Parameter(Tensor, metaclass=Marker):
  pass


class Left:
  pass


class Right:
  pass


class Both(Left, Right):
  pass


class NoScan(list):
  def __iter__(self):
    raise AssertionError("dispatch traversed a list")

  def __len__(self):
    raise AssertionError("dispatch read the length")


def error(kind, why, f, *args):
  try:
    f(*args)
  except kind as e:
    assert why in str(e), e
  else:
    raise AssertionError((kind, why, f, args))


events = []
comparisons = []
fail_comparison = False
broken = object()
api = ModuleType("dispatch_api")
api.Tensor, api.Parameter = Tensor, Parameter
api.Left, api.Right = Left, Right
api.record = lambda n: events.append(n) or n
api.save = lambda x: events.append("operand") or x
sys.modules[api.__name__] = api
sys.path.insert(0, str(Path.cwd()))
import multi_client as client

a, b = Tensor(), Tensor(True)
assert type(a) is type(b)
assert client.annotations(a) == ("tensor",) * 3
assert client.annotations(b) == ("parameter",) * 3
assert client.lookup(b) == ("method", "parameter")
assert client.untyped(7) == "object"
assert client.untyped(Parameter()) == "parameter"
saved = client.saved()
for call in (saved, client.contextual):
  assert call(a) == "tensor"
  assert call(b) == "parameter"
  assert call(a) == "tensor"
  assert call(1) == "object"
assert client.generic(a) == "fallback"
assert client.generic(b) == "parameter"
error(LookupError, "failed hook", client.untyped, broken)
for x, y, expected in [
  (a, a, "both"),
  (a, b, "right"),
  (b, a, "left"),
  (b, b, "pair"),
  (a, 1, "other"),
]:
  events.clear()
  assert client.pair(x, y) == expected
  assert events == ["parameter"] * 2, events

comparisons.clear()
assert client.pair(b, b) == "pair"
assert comparisons == [(Tensor, Parameter)], comparisons
comparisons.clear()
events.clear()
assert client.pair(4, broken) == "other"
assert events == ["parameter"] and not comparisons
fail_comparison = True
assert client.untyped(a) == "tensor"
error(LookupError, "failed comparison", client.untyped, b)
fail_comparison = False
assert client.untyped(b) == "parameter"
b.marker = False
assert client.untyped(b) == "tensor"
b.marker = True

events.clear()
assert client.pick(Left()) == 1
assert client.pick(Right()) == 2
assert events == ["operand", 1, "operand", 2]
events.clear()
error(TypeError, "ambiguous call", client.pick, Both())
error(TypeError, "no matching overload", client.pick, None)
assert events == ["operand", "operand"]
assert client.failed(None) and client.failed(Both())
assert not client.failed(Left())

assert client.changed(2**70, 3) == 2**70 + 2
assert client.changed(True, 3) is False
assert client.changed("a", "b") == "ab"
assert client.changed(7, "b") == "text"
assert client.changed(None, 0) == "other"

assert client.first(NoScan([42, "ignored"])) == 42
assert client.first(5) == -1
error(TypeError, "int", client.first, NoScan(["x"]))
error(TypeError, "ambiguous call", client.ambiguous, NoScan())
assert client.known(NoScan()) == "numbers"
assert client.shared() == ("goo",) * 3
assert client.plain({}) == "python"
assert client.plain(1) == "other"

def change(state, mapping, keys):
  assert state is mapping is keys
  mapping["steps"] += 1

assert client.aliases(change) == ("goo", "goo", "goo", "goo", 1)
assert client.identify_raw({}) == "mapping"
assert client.identify_raw([]) == "iterable"

events.clear()
assert client.category(b) == "parameter"
assert events == ["parameter"], events
assert client.category("hello") == "text"
assert client.category(a) == "other"
for call in (client.unary, client.labeled):
  assert call(2**60) == 2**60
  error(TypeError, "no matching overload", call, "hello")
assert not client.is_parameter(a)
assert client.is_parameter(b)
assert client.side(a, b) == 2
assert client.side(b, a) == 1
error(TypeError, "ambiguous call", client.side, b, b)
assert client.inherited(a) == "base"
assert client.inherited(b) == "special"
assert client.inherited("x") == "base"
assert client.inherited(2) == "other"
assert client.raw_seq("s") == "text"
assert client.raw_seq(NoScan()) == "sequence"
assert client.typed_seq(NoScan()) == "unknown"
for f in (client.nullable, client.from_item):
  assert f(3) == 3
  assert f(None) is None
  error(TypeError, "no matching overload", f, True)
assert client.live_list(NoScan()) == "list"
assert client.raw_list(NoScan()) == "list"
assert client.raw_list(()) == "sequence"
assert client.owner(b, b) == ("same", "same")
assert client.owner(b, a) == ("other", "other")

assert client.widths(1) == ("narrow", "integer")
assert client.widths(True) == ("narrow", "other")
assert client.message(ValueError("data")) == "data"
assert client.message(TypeError("shape")) == "exception"
assert client.message("hi") == "other"
