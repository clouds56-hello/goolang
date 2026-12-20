from pathlib import Path
import sys
sys.path.insert(0, str(Path.cwd()))
import client
from api import Box, events


def rejects(function, *args):
  try:
    function(*args)
  except TypeError:
    return
  raise AssertionError((function, args))


class Model(Box):
  pass


t = Model("goo")
assert client.attach(t) is t
assert events == []
assert client.maybe(t) is t and client.maybe(None) is None
assert client.follow(t) is None
t.next = t
assert client.follow(t) is t
t.child = Box("first")
n = Box(4)
n.child = lambda: 8
assert client.check(t, n, Box(1.5), t) == "FIRST"
assert t.label == "GOO"
assert client.items([t])[0] is t
assert client.indirect(t, lambda x: x) is t
callback = client.callback()
assert callback(t) == "GOO"
rejects(callback, 0)
rejects(client.attach, object())
rejects(client.maybe, True)
rejects(client.items, [t, 1])
rejects(client.indirect, t, lambda x: 1)
rejects(client.read, n)


def replace():
  events.append("replace")
  t.child = Box("second")


events.clear()
assert client.saved(t, replace) == ("first1", "second2")
assert events == ["read", "replace", "call", "read", "call"]
assert client.recover(t)
t.child = lambda x: "invalid replacement"
assert not client.recover(t)
t.next = False
rejects(client.follow, t)
del t.label
try:
  client.read(t)
except AttributeError:
  pass
else:
  raise AssertionError("missing attribute")
