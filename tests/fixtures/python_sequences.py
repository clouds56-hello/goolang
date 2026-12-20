"""Ensure nested host inputs are checked before default expressions."""

from pathlib import Path
import sys

sys.path.insert(0, str(Path.cwd()))
import rows as api


def reject(call):
  try:
    call()
  except TypeError:
    return
  raise AssertionError("expected TypeError")


class Trap:
  def __int__(self):
    raise AssertionError("called __int__")

  def __eq__(self, other):
    raise AssertionError("called __eq__")

  def __iter__(self):
    raise AssertionError("called __iter__")

  def __len__(self):
    raise AssertionError("called __len__")


class FancyList(Trap, list):
  pass


class FancyTuple(Trap, tuple):
  pass


class FancyNumber(Trap, int):
  pass


class TrickyType(type):
  def __eq__(self, other):
    raise AssertionError("checked types using equality")

  def __hash__(self):
    raise AssertionError("hashed an untrusted class")


class Other(metaclass=TrickyType):
  pass


assert api.tuple() == 1
assert api.sizes(batches=[]) == []
assert api.empties([None], None) == [None]
reject(lambda: api.empties([()], None))
reject(lambda: api.empties([], 0))
assert api.flags([(False, None, b"", "", bytearray(), 1.0)]) == 1
assert api.numbers([1j]) == 1
reject(lambda: api.numbers([0.0]))
for wrong in [0, 1, [False], (False,), True, None, FancyTuple((0, []))]:
  reject(lambda: api.pairs(wrong))
assert api.pairs((2**128, [-7, 1])) == 2**128 + 2
for bad in (1.0, True, "2", False, None, Trap(), FancyNumber(3), Other()):
  reject(lambda: api.sizes([("ok", []), ("test", [7, bad])]))
for bad in (("no-list", (1,)), (None, [1]), ("short",), ("long", [1], 1),
    ["wrong", []], ("test", FancyList([1])), FancyTuple(("test", [1]))):
  reject(lambda: api.sizes([bad]))
reject(lambda: api.sizes(FancyList([])))
reject(lambda: api.sizes(("abc", [])))
assert api.sizes([("test", [2**512, -(2**512)])]) == [2]

events = []


def bonus():
  events.append("bonus")
  return 2


reject(lambda: api.total(bonus, labels=[3, True]))
reject(lambda: api.total(bonus, labels=[3, ...]))
reject(lambda: api.total(bonus, labels=FancyList()))
assert events == []
assert api.total(bonus, labels=...) == 3
assert api.total(bonus, labels=[2, 3]) == 7
assert events == ["bonus", "bonus"]

item = Trap()
valid = [(10000, [1001, -3000, 2**31 - 1, -(2**31)], item)]
data = valid + [(2**32, [-(2**33) - 17, 2**63 + 7, -1], item), (2**31, [], item)]
for run in (api.entries, api.records):
  for _ in range(50):
    output = run(data)
    assert output[0][1] == valid[0][1]
    assert output[1][:2] == (0, [-17, 7, -1])
    assert output[2][:2] == (-(2**31), [])
    assert all(row[2] is item for row in output)
    assert data[1][0] == 2**32 and data[1][1][1] == 2**63 + 7
    if api.__file__.endswith(".pyc"):
      assert run(valid) is valid
      assert output is not data and output[0] is data[0]
      assert output[1] is not data[1] and output[1][1] is not data[1][1]
      assert output[2][1] is data[2][1]

reject(lambda: api.entries([(1, [3.0], item)]))
assert api.entries([]) == []
assert api.chosen([2**64 + 33]) == 33
assert api.chosen([-2**150 - 8]) == -8
assert api.chosen([], value=5) == 5
reject(lambda: api.chosen([3, True]))
reject(lambda: api.chosen([1, 3, Other()], value=7))
groups = [[(3, [0, 1]), (2**31, [1, 2**128])], [], [(3, [])]]
out = api.matrix(groups)
assert out == [[(3, [0, 1]), (-(2**31), [1, 2**128])], [], [(3, [])]]
if api.__file__.endswith(".pyc"):
  assert out is not groups and out[0] is not groups[0]
  assert out[0][0] is groups[0][0] and out[0][1][1] is groups[0][1][1]
  assert out[1] is groups[1] and out[2] is groups[2]
reject(lambda: api.matrix([[], [(4, [0, True])]]))
