from pathlib import Path
import sys
import torch

sys.path.insert(0, str(Path.cwd()))
import linear

layer = torch.nn.Linear(3, 2, bias=False)
x = torch.tensor([[1.0, 2.0, 3.0]], requires_grad=True)
with torch.no_grad():
  layer.weight.fill_(1.0)
events = []


def hook(module, args, output):
  events.append(module)
  assert args[0] is x
  return output * 2


handle = layer.register_forward_hook(hook)
try:
  for pair in (linear.compare, linear.saved):
    events.clear()
    x.grad = None
    layer.zero_grad()
    direct, called = pair(layer, x)
    assert events == [layer]
    assert torch.equal(direct, torch.tensor([[6.0, 6.0]]))
    assert torch.equal(called, 2 * direct)
    (direct + called).sum().backward()
    assert torch.equal(x.grad, torch.full_like(x, 6.0))
    assert torch.equal(layer.weight.grad, 3 * x.expand(2, 3))
finally:
  handle.remove()
