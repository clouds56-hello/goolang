import inspect
import marshal
from pathlib import Path
import sys

sys.path.insert(0, ".")
import mixed as m

# Inspect both compiled implementations, then exercise the usual API.
native = vars(m)["$native"]
entries = [fn for name, fn in vars(m).items() if name.startswith("$native.f")]
assert entries and all(inspect.isbuiltin(fn) and fn.__self__ is native for fn in entries)
assert type(vars(m)["$wasm"]).__module__ == "_goo_wasm"
code = marshal.loads(Path(m.__file__).read_bytes()[16:])
assert any(isinstance(c, bytes) and c.startswith(b"\0asm") for c in code.co_consts)
assert m.pipeline("a☄b中文字↩") == 5
assert m.tokenize("a☄b中文字↩") == list(map(ord, "a☄b中文字↩"))
assert m.classify([-(2**300), 0, 129, 2**300]) == 2
values = [
  (2**31 - 1, True, n, -1.125, 1.25 + 3.25j, "🐍\0", b"\x00\xff")
  for n in (0, 1, -1, -128, 128, -129, 2**199, -(2**3000))
]
copied = m.echo(values)
assert copied == values and copied is not values
for row in copied:
  key, flag, total, weight, phase, label, data = row
  adjusted = m.adjust(row)
  expected = (-(2**31), not flag, total + 123456, weight * 2.5, phase * 2, label + "茶", data + b"!")
  assert adjusted == expected
  assert m.echo([adjusted]) == [expected]
assert m.echo([]) == []
assert m.twice(1.25) == 2.5
assert m.positive(0) is False
assert m.positive(7) is True
assert m.check(1) is None
x = object()
assert m.identity(x) is x
path = Path("source")
assert m.path(path) is path
error = KeyError("live exception")


def fail():
  raise error


try:
  m.execute(fail)
  assert False
except KeyError as e:
  assert e is error
try:
  m.get([], 0)
  assert False
except RuntimeError as e:
  assert "Goo Wasm" in str(e)
for i in range(4):
  assert m.caught([], i)
  assert m.get([7] * 8192, 8000) == 7
  assert not m.caught([4], 0)
assert m.add(9) == 19
assert m.scale(9) == 18
assert m.add(x=10, y=2) == 12
assert m.scale(x=10, y=2) == 20
assert m.add(2**31 - 1, 1) == -(2**31)
assert m.callback()(40) == m.apply_native(41) == 42
seen = []
assert m.ordered(lambda n: seen.append(n) or n) == 6
assert seen == [3, 2]

# The host uses the selected entries even via a stored Goo function.
wasm = vars(m)["$wasm"]
calls = []


def record(name, args):
  calls.append(name)
  return wasm(name, args)


vars(m)["$wasm"] = record
assert m.pipeline("A") == 0
assert m.callback()(40) == 42
assert len(calls) == 2
assert m.apply_native(7) == 8
assert len(calls) == 2

# A public i32 addition usually has a direct Python optimization.
# Both direct and stored calls must use the extension when marked.
calls.clear()
for name, fn in list(vars(m).items()):
  if name.startswith("$native.f"):
    def trace(*args, fn=fn):
      calls.append(args)
      return fn(*args)
    vars(m)[name] = trace
assert m.plus(20, 22) == 42
assert m.pipeline("b") == 0
assert calls[:2] == [(20, 22), ("b",)]
