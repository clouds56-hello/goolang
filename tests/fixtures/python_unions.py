import gc
from pathlib import Path
import sys
from types import SimpleNamespace

sys.path.insert(0, str(Path.cwd()))
from union_api import Child, Item, events
import client


def rejects(fn, value):
  try:
    fn(value)
  except TypeError:
    return
  raise AssertionError((fn, value))


item = Item(8)
child = Child(3)
assert client.derived(child) is child
assert client.direct(child, True) is child
assert client.direct(child, False) is None
assert client.defaulted() is None
assert client.defaulted(item) is item

for x in [item, child, None]:
  for fn in [client.call, client.explicit, client.bound, client.declared]:
    assert fn(x) is x
    rejects(fn, ("bad", x))
  assert client.value(x) == (-1 if x is None else x.n + 1)
  events.clear()
  callback = client.callback(x)
  gc.collect()
  assert callback() is x
  assert callback(x=child) is child
  rejects(callback, "invalid")
  assert events == [x, child], events
  assert client.saved(lambda y: y, x) is x
  box = SimpleNamespace(values=[0])
  calls = []
  client.send(lambda *args, **kw: calls.append((args, kw)), box, x)
  assert box.attr is x and box.values[0] is x
  assert calls == [((x,), {"item": x}), ((x, None), {"item": x})], calls

for x in [None, False, True, 0, 2 ** 96, 3.5, 2j]:
  out = client.numbers(x)
  assert type(out) is type(x) and out == x
rejects(client.numbers, "2")
assert [client.scalar(x) for x in [None, -4, 7]] == ["missing", "NEGATIVE", "8"]
assert client.choose(None) == 2 and client.choose(5) == 7
assert client.nested([("first", item), ("next", None)]) == {"first": item, "next": None}
rejects(client.nested, [("bad", 1)])
xs = [child, None, item]
ys = client.checked(xs)
assert ys == xs and ys is not xs and ys[0] is child
assert client.checked(None) is None
rejects(client.checked, [False])
rejects(client.checked, (item,))
data = bytearray(b"goo")
out = client.buffer(data)
assert out == data and type(out) is bytearray and out is not data
assert client.buffer(None) is None
events.clear()
assert client.recover(lambda: events.append("ok") or item)
assert not client.recover(lambda: events.append("bad") or False)
assert events == ["ok", "bad"]
