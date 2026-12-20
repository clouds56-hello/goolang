from pathlib import Path
import sys
sys.path.insert(0, str(Path.cwd()))
from items import Entry, Table, events, failure
import client

first = Entry(10)
second = Entry(20)
table = Table(first)


def receiver():
  events.append("receiver")
  return table


def key():
  events.append("key")
  return 0


assert client.order(receiver, key) is first
assert events == ["receiver", "key", ("read", 0)]
events.clear()


def change():
  table[0] = second


assert client.live(table, change) == (first, 11, 22, 20)
assert events == [
  ("read", 0), ("write", 0, second), ("call", 1),
  ("read", 0), ("call", 2), ("read", -1),
]
assert client.get(table, -1) is second
assert client.tuple_key(table) == 20
assert client.axes(table) == "axes"
assert client.sliced(table) == [second]
assert client.plain(Table("abc")) == "ABC"
assert client.discovered(Table(3)) == 4
events.clear()
client.put(table)
assert events == [("write", "append", "different setter")]
assert table.data == [second, "different setter"]
try:
  client.get(table, 42)
except LookupError as error:
  assert error is failure
else:
  raise AssertionError("expected the original Python exception")
try:
  client.get(table, 100)
except IndexError:
  pass
else:
  raise AssertionError("expected an index error")
try:
  client.dot(table)
except AttributeError:
  pass
else:
  raise AssertionError("the signature name should not create a method")
table[0] = "invalid"
events.clear()
assert client.recover(table, key)
assert events == [("read", 0)]
