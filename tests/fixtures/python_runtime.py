"""Exercise one compiled module with the fallback and the optional helper."""

import os
import sys
from types import ModuleType


def load():
  module = importlib.util.module_from_spec(spec)
  spec.loader.exec_module(module)
  return module


class Subclass(int):
  pass


def check(module):
  assert module.add(y=1, x=2**31 - 1) == -(2**31)
  assert module.flip(-2**31, -1) == 2**31 - 1
  assert module.add(2**130 + 3, -2**150 + 2) == 5
  assert module.twice(-1, 0) == -2
  assert module.nested(2**31 - 2, 1) == -(2**31)
  assert module.step(2**31 - 1) == -(2**31)
  assert module.add_i32() == 17
  assert module.wide(2**31 - 1, 1) == 2**31
  assert module.dynamic("go", "o") == "goo"
  for bad in [True, Subclass(4), 1.5, "3"]:
    for fn in [module.add, module.flip, module.twice, module.nested, module.step]:
      for args in [(bad, 1), (1, bad)]:
        try:
          fn(*args)
        except TypeError as err:
          assert str(err) == "expected i32", err
        else:
          raise AssertionError((fn, args))


check(m)

# Supply a visible operation to check the generated call sites and once-only
# binding, even when the optional Rust crate has not been built.
runtime = ModuleType("_goo_runtime")
calls = []


def trace(x, y):
  calls.append((x, y))
  return m.add(x, y)


runtime.add_i32 = trace
sys.modules[runtime.__name__] = runtime
accelerated = load()
del runtime.add_i32
assert accelerated.nested(20, 21) == 42
assert calls == [(20, 21), (41, 1)]
assert accelerated.add(2**80, 1) == 1
assert calls[-1] == (2**80, 1)
check(accelerated)
try:
  load()
except AttributeError:
  pass
else:
  raise AssertionError("an incompatible runtime must fail to load")
del sys.modules[runtime.__name__]


class Broken:
  def find_spec(self, name, path, target=None):
    if name == "_goo_runtime":
      raise ModuleNotFoundError("missing dependency", name="dependency")


sys.meta_path.insert(0, Broken())
try:
  load()
except ModuleNotFoundError as err:
  assert err.name == "dependency"
else:
  raise AssertionError("a broken installation must surface its error")
finally:
  sys.meta_path.pop(0)

# A directory containing the built extension or its installed wheel.
if directory := os.environ.get("GOO_TEST_PYTHON_RUNTIME"):
  sys.path.insert(0, directory)
  import _goo_runtime
  installed = load()
  assert vars(installed)["$add_i32"] is _goo_runtime.add_i32
  check(installed)
