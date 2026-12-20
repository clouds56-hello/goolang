"""Validate typed Python results on the bytecode and native hosts."""

from contextlib import suppress
import gc
import importlib.util
import sys
from types import ModuleType
import weakref

calls = 0


def read(value):
  global calls
  calls += 1
  if isinstance(value, BaseException):
    raise value
  return value


lib = ModuleType("goo_result_rows")
lib.read = read
lib.identity = lambda x: x
sys.modules[lib.__name__] = lib
spec = importlib.util.spec_from_file_location("row_values", sys.argv[1])
api = importlib.util.module_from_spec(spec)
spec.loader.exec_module(api)


def reject(call, value, error=TypeError):
  before = calls
  try:
    call(value)
  except error:
    assert calls == before + 1
    return
  raise AssertionError(f"expected {error.__name__}")


class Trap:
  def __int__(self):
    raise AssertionError("unexpected __int__")

  def __float__(self):
    raise AssertionError("unexpected __float__")

  def __eq__(self, other):
    raise AssertionError("unexpected __eq__")

  def __iter__(self):
    raise AssertionError("unexpected __iter__")

  def __getitem__(self, index):
    raise AssertionError("unexpected __getitem__")

  def __len__(self):
    raise AssertionError("unexpected __len__")


class OtherList(Trap, list):
  pass


class OtherTuple(Trap, tuple):
  pass


class OtherInt(Trap, int):
  pass


class OtherText(Trap, str):
  pass


class OtherBytes(Trap, bytearray):
  pass


marker = Trap()
ids = [-2**31, 0, 2**31 - 1]
data = bytearray(b"abc")
row = ("水\0🌍", ids, data, marker)
source = [row, row]
result = api.rows(source)
assert result == source and result is not source and calls == 1
for item in result:
  assert item[1] is not ids and item[2] is not data
  assert item[3] is marker
result[0][1][0] = 8
result[0][2][0] = 100
assert result[1] == row and ids[0] == -2**31 and data == b"abc"
ids[-1] = 9
data[1] = 42
assert result[1][1][-1] == 2**31 - 1 and result[1][2] == b"abc"
assert result[1][3] is marker and api.recover(source) == source
refs = [data, marker, source, None]
objects = api.objects(refs)
assert objects is not refs and all(a is b for a, b in zip(objects, refs))
assert api.batches([[], [1], []]) == [[], [1], []]
assert api.rows([]) == []
wide = tuple(range(300))
assert api.wide(wide) == wide
reject(api.wide, wide[:-1] + (False,))
reject(api.wide, wide + (400,))
scalars = (-(2**400), True, -0.25, 2-7j, b"\x00\xff", None)
assert api.mixed(scalars) == scalars
for i, bad in enumerate((False, 1, 0, 1.0, data, 0)):
  reject(api.mixed, scalars[:i] + (bad,) + scalars[i + 1:])

for invalid in (
  OtherList(source), tuple(source), [OtherTuple(row)], [list(row)],
  [row[:-1]], [row + (1,)], [(OtherText("a"), ids, data, None)],
  [("x", OtherList(ids), data, None)], [("x", ids, OtherBytes(b""), None)],
  [("x", ids, bytes(data), None)], [("x", [False], data, None)],
):
  reject(api.rows, invalid)
  assert isinstance(api.recover(invalid), TypeError)
for invalid in (True, 1.25, "1", marker, OtherInt(2), None):
  reject(api.batches, [[0], [1, invalid]])
for invalid in (-2**31 - 1, 2**31, 2**300):
  reject(api.batches, [[invalid]], OverflowError)
  assert isinstance(api.recover([row, ("x", [invalid], data, None)]), OverflowError)
reject(api.batches, [[2**31, True]], OverflowError)
reject(api.batches, [[True, 2**31]])
reject(api.names, [("\ud800", [])], UnicodeEncodeError)
assert api.names([("n", [-(2**500)])]) == [("n", [-(2**500)])]
reject(api.names, [("n", [1 << (8 * 2**24)])], OverflowError)
reject(api.rows, [("n", [], bytearray(2**24 + 1), None)], OverflowError)
reject(api.inspect, [[None] * (2**22 + 1)], OverflowError)

failure = LookupError("sentinel")
assert api.recover(failure) is failure
reject(api.recover, KeyboardInterrupt(), KeyboardInterrupt)
assert api.through([row], suppress(TypeError)) == 1
assert api.through([row, 1], suppress(TypeError)) == -1
assert api.through([row, ("bad", [2**40], data, None)], suppress(OverflowError)) == -1


def exercise_failure():
  token = Trap()
  ref = weakref.ref(token)
  for _ in range(100):
    reject(api.rows, [("abc", [1], data, token), ("abc", [True], data, token)])
  return ref


ref = exercise_failure()
gc.collect()
assert ref() is None
assert api.inspect([[1, 2]] * 5000) == (5000, 2)
assert api.rows([row]) == [row]
