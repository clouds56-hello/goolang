"""Both Python hosts retain identity at class-typed boundaries."""

from collections import UserList
import gc
from pathlib import Path, PurePath
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import python_classes as api


def reject(fn, *args, error=TypeError):
  try:
    fn(*args)
  except error:
    return
  raise AssertionError((fn, args))


class ModelFile(type(Path())):
  pass


path = ModelFile("models/input.bin")
assert api.dispatch_types(path, path) == ("path", "path", "python")
assert api.dispatch_types(path, "name") == ("path", "object", "python")
assert api.same(path) is path
assert api.erased(path) is path
assert api.downcast(path) is path
assert api.check(path) is path
assert api.through(path) == (path, "input.bin")
assert api.recovered(path)
assert not api.recovered("wrong")
assert api.binding(lambda: path) is path
assert api.failure(lambda: "wrong")
assert not api.failure(lambda: path)
assert api.callback()(path) is path
assert api.saved(path)() is path

for fn in (api.same, api.check, api.through, api.callback()):
  reject(fn, "models/input.bin")
  reject(fn, PurePath("input.bin"))
reject(api.downcast, PurePath("input.bin"))
reject(api.binding, lambda: "bad")
reject(api.invalid, 7)

data = {"a": [(path, 2)]}
assert api.rows(data)[0] is path
copy = api.container(lambda: data)
assert copy["a"][0][0] is path
data["a"].clear()
assert copy == {"a": [(path, 2)]}
reject(api.rows, {"a": [("other", 1)]})
reject(api.container, lambda: {"a": [("other", 1)]})


class Broken:
  @property
  def __class__(self):
    raise RuntimeError("instance hook")


reject(api.check, Broken(), error=RuntimeError)
assert not api.recovered(Broken())


class Layer(UserList):
  def forward(self, value):
    return value + 1

  def __call__(self, value):
    return value * 2

  def __enter__(self):
    return "open"

  def __exit__(self, *exc):
    self.closed = True


layer = Layer([1, 2])
other = UserList([3])
assert api.dispatch(layer, 2) == 6
assert api.open(layer) == "open" and layer.closed
assert api.operations(layer, other) == (11, False, [9, 2, 3])
assert layer.extra is other
assert api.operations(layer, layer) == (11, True, [9, 2, 9, 2])
assert api.hold(lambda: path) is path
reference = weakref.ref(path)
callback = api.saved(path)
del path, copy
gc.collect()
assert reference() is not None and callback() is reference()
