"""Type checks must never invoke a Python conversion protocol."""

from pathlib import Path
import sys

sys.path.insert(0, str(Path.cwd()))
import ascription as api


def rejected(operation, value, error=TypeError):
  try:
    operation(value)
  except error:
    return
  raise AssertionError((operation, value))


calls = []


class Coercible:
  def __int__(self):
    calls.append("int")
    return 17

  def __bool__(self):
    calls.append("bool")
    return True

  def read(self):
    calls.append("read")
    return ["first", "last"]


class Derived(int):
  pass


item = Coercible()
assert api.untouched(item) is item
for value in [True, 4.0, "42", Derived(9), None, item]:
  rejected(api.checked, value)
assert calls == []
assert api.converted(item) == 17
assert api.truth(item) is True
assert api.octets([65, 66]) == b"AB"
assert api.octets(3) == bytes(3)
rejected(api.octets, "abc")
assert api.chain(item) == "LAST"
assert calls == ["int", "bool", "read"]
assert api.checked(2**513) == 2**513
assert api.converted("42") == 42
assert api.converted_i32(2**32 + 5) == 5
rejected(api.narrowed, 2**32 + 5, OverflowError)
assert api.recovery(lambda: True) == -1
assert api.recovery(lambda: 23) == 23
assert api.recovery(lambda: 1 / 0) == -1
values = iter([{"numbers": [53]}, 7, "GOO", [9], None])
assert api.once(values.__next__) == 53
assert api.captures(values.__next__) == (7, "goo", 9)
assert next(values) is None
assert api.result_path(iter([1, 2, 3, 4]).__next__, True) == (1, 2, 3, 4)
assert api.result_path(iter([1]).__next__, False) == (1, 20, 30, 40)
rejected(lambda fetch: api.result_path(fetch, True), iter([1, 2, True]).__next__)
source = [{"key": (5, ["blue"], item)}]
copy = api.rows(source)
assert copy == source and copy[0]["key"][2] is item
source[0]["key"][1][0] = "red"
assert copy[0]["key"][1][0] == "blue"
rejected(api.rows, [{"key": (True, [], item)}])
rejected(api.texts, ["a", 1])
rejected(api.texts, ("a", "b"))
assert api.texts(["hello"]) == ["hello"]
