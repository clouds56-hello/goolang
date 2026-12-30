import io
import os
import sys
from copy import deepcopy
from inspect import signature

import torch
from torch import nn

sys.path.insert(0, ".")
from torch_layers import Projection, Square, apply, square


class Residual(Projection):
  def forward(self, x):
    return x + super().forward(x)


device = torch.device(os.environ.get("GOO_TORCH_DEVICE", "cpu"))
# PyTorch owns the autograd node and the saved tensor version checks.
assert issubclass(Square, torch.autograd.Function)
assert tuple(signature(Square.forward).parameters) == ("ctx", "x")
assert tuple(signature(Square.backward).parameters) == ("ctx", "grad")
scalar = torch.tensor(3.0, device=device, requires_grad=True)
value = square(scalar)
assert value.item() == 9.0 and value.grad_fn.saved_tensors[0] is scalar
value.backward()
assert scalar.grad.item() == 6.0

grad = torch.tensor(2.0, device=device, requires_grad=True)
first, = torch.autograd.grad(Square.apply(scalar), scalar, grad, create_graph=True)
assert first.item() == 12.0
try:
  first.backward()
except RuntimeError as error:
  assert "once_differentiable" in str(error)
else:
  raise AssertionError("backward should be first-order only")

pending = square(scalar)
with torch.no_grad():
  scalar.add_(1.0)
try:
  pending.backward()
except RuntimeError as error:
  assert "modified by an inplace operation" in str(error)
else:
  raise AssertionError("saved tensor mutation went undetected")

torch.manual_seed(31)
layer = Projection(width=4)
assert issubclass(Projection, nn.Module) and type(layer) is Projection
assert Projection.__module__ == "torch_layers"
assert tuple(signature(Projection).parameters) == ("width",)
assert tuple(signature(layer.forward).parameters) == ("x",)
assert set(dict(layer.named_parameters())) == {"gain", "proj.weight", "proj.bias"}
assert set(dict(layer.named_buffers())) == {"offset"}
assert set(layer.state_dict()) == {"offset", "gain", "proj.weight", "proj.bias"}
assert layer.eval() is layer and not layer.training and not layer.proj.training
assert layer.train() is layer and layer.training and layer.proj.training
layer.to(device=device, dtype=torch.float64)
layer.offset.fill_(0.125)
assert layer.offset.dtype == layer.proj.weight.dtype == torch.float64
assert layer.offset.device == layer.gain.device == layer.proj.bias.device
reference = deepcopy(layer)
x = torch.randn(3, 4, dtype=torch.float64, device=device, requires_grad=True)
value = x.detach().clone().requires_grad_()

# A hook can replace the result, so calling forward directly would give
# a numerically different answer as well as skipping the event.
calls = []


def change(owner, args, result):
  calls.append((owner, args[0]))
  return result + 1


hook = layer.register_forward_hook(change)
actual = apply(layer, x)
torch.testing.assert_close(actual, layer.forward(x=x) + 1)
assert len(calls) == 1 and calls[0][0] is layer and calls[0][1] is x
hook.remove()
expected = reference.proj(value).tanh() * reference.gain + reference.offset + 1
torch.testing.assert_close(actual, expected)
actual.square().mean().backward()
expected.square().mean().backward()
torch.testing.assert_close(x.grad, value.grad)
for param, other in zip(layer.parameters(), reference.parameters(), strict=True):
  assert param.grad is not None
  torch.testing.assert_close(param.grad, other.grad)
before = layer.proj.weight.detach().clone()
for model in (layer, reference):
  torch.optim.SGD(model.parameters(), lr=0.1).step()
assert not torch.equal(layer.proj.weight, before)
for param, other in zip(layer.parameters(), reference.parameters(), strict=True):
  torch.testing.assert_close(param, other)

# Restore through the public state API. A subclass inherits the Goo
# initializer and its Python override stays visible to a Goo caller.
stream = io.BytesIO()
torch.save(layer.state_dict(), stream)
stream.seek(0)
restored = Residual(4).to(device=device, dtype=torch.float64)
restored.load_state_dict(torch.load(stream, weights_only=True))
torch.testing.assert_close(apply(restored, x), x + layer(x=x))
torch.testing.assert_close(nn.Sequential(layer, nn.ReLU())(x), layer(x).relu())
layer.proj = nn.Identity()
torch.testing.assert_close(apply(layer, x), x.tanh() * layer.gain + layer.offset)

for call in [
  lambda: apply(nn.Module(), x),
  lambda: layer.forward(1),
  lambda: Projection(width="4"),
]:
  try:
    call()
  except TypeError:
    pass
  else:
    raise AssertionError("expected the declared input type to be checked")
