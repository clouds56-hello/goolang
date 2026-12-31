"""Check the optional bytecode binding without CUDA, torch or TileLang."""
import importlib.util
import sys
from types import ModuleType, SimpleNamespace

torch = sys.modules["torch"] = ModuleType("torch")
torch.Tensor = type("Tensor", (), {})
torch.cuda = SimpleNamespace()
torch.autograd = sys.modules["torch.autograd"] = ModuleType("torch.autograd")
torch.autograd.forward_ad = SimpleNamespace()
spec = importlib.util.spec_from_file_location("tile_ops", sys.argv[1])


def load():
  module = importlib.util.module_from_spec(spec)
  spec.loader.exec_module(module)
  return module, vars(module)["$python.$tile_cache"]


# An older extension can still accelerate i32 addition.
assert load()[1] == {}
runtime = sys.modules["_goo_runtime"] = ModuleType("_goo_runtime")
runtime.add_i32 = int.__add__
old, cache = load()
assert cache == {} and vars(old)["$add_i32"] is runtime.add_i32

# The adapter is bound once per module. It receives the current values
# and the same private cache used by the ordinary Goo compiler path.
x, w, out = torch.Tensor(), torch.Tensor(), torch.Tensor()
calls = []


def launch(module, ad, entries, plan, inputs, scalars):
  assert module is torch and ad is torch.autograd.forward_ad
  assert entries is state["entries"] and plan["anchor"] == 0
  assert inputs == [x, w]
  calls.append(scalars)
  return out


runtime.tile_cache_v1 = lambda: dict(entries={}, launch=launch)
ops, state = load()
assert load()[1]["entries"] is not state["entries"]
del runtime.tile_cache_v1
assert ops.rms_norm(x, w, 0.5) is out
assert ops.rms_norm(x, w, 2.0) is out
assert calls == [[0.5], [2.0]]
assert "tilelang" not in sys.modules
