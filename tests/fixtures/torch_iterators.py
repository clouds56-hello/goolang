"""Compare Goo's live layer loop with PyTorch's original encoder."""

from pathlib import Path
import sys
import torch
from torch import nn

sys.path.insert(0, str(Path.cwd()))
import client

torch.set_num_threads(1)
torch.manual_seed(27)


def layer():
  return nn.TransformerEncoderLayer(8, 2, 16, batch_first=True, dropout=0.0)


model = nn.TransformerEncoder(layer(), 3, enable_nested_tensor=False)


def check(dtype):
  model.to(dtype=dtype)
  x = torch.randn(2, 4, 8, dtype=dtype, requires_grad=True)
  events = []

  def scale(block, args, output):
    events.append(block)
    return output * 1.5

  handles = [block.register_forward_hook(scale) for block in model.layers]
  try:
    actual = client.encode(model, x)
    assert events == list(model.layers)
    events.clear()
    expected = model(x)
    assert events == list(model.layers)
  finally:
    for handle in handles:
      handle.remove()
  assert torch.equal(actual, expected)
  numbered = client.numbered(model)
  assert [i for i, _ in numbered] == list(range(len(model.layers)))
  assert all(layer is model.layers[i] for i, layer in numbered)
  names = list(model.named_parameters())
  assert len(names) == 36
  for (a, p), (b, q) in zip(client.named(model), names, strict=True):
    assert a == b and p is q
  weights = list(model.parameters())
  assert all(a is b for a, b in zip(client.parameters(model), weights, strict=True))
  seed = torch.randn_like(actual)
  left = torch.autograd.grad(actual, [x, *weights], seed)
  right = torch.autograd.grad(expected, [x, *weights], seed)
  assert all(torch.equal(a, b) for a, b in zip(left, right, strict=True))
  gradients = left[1:]
  assert client.checked(model, gradients) == [True] * len(names)
  rows = client.named_gradients(model, iter(gradients))
  for i, (row, (name, p)) in enumerate(zip(rows, names, strict=True)):
    index, label, weight, gradient = row
    assert i == index and name == label
    assert weight is p is model.get_parameter(label)
    assert gradient is gradients[i]
  for bad, error in [(gradients[:-1], ValueError), (gradients + (x,), ValueError), ([None], TypeError)]:
    try:
      client.named_gradients(model, bad)
    except error:
      pass
    else:
      raise AssertionError(("expected gradient mismatch", error))


for dtype in [torch.float32, torch.float64]:
  check(dtype)
  previous = model.layers[1]
  model.layers[1] = layer()
  check(dtype)
  assert all(p is not previous.linear1.weight for p in client.parameters(model))

model.layers[1] = nn.Identity()
assert client.first(model) is model.layers[0]
events = []
handle = model.layers[2].register_forward_hook(lambda *args: events.append("last"))
try:
  client.encode(model, torch.randn(2, 4, 8, dtype=torch.float64))
except TypeError as error:
  assert "TransformerEncoderLayer" in str(error), error
else:
  raise AssertionError("missing check for a replaced block")
finally:
  handle.remove()
assert events == []
