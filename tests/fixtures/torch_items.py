"""Read a live encoder stack through Goo and compare one block with PyTorch."""

from pathlib import Path
import sys
import torch
from torch import nn

sys.path.insert(0, str(Path.cwd()))
import client

torch.set_num_threads(1)
torch.manual_seed(42)


def new_layer():
  return nn.TransformerEncoderLayer(8, 2, 16, dropout=0.0, batch_first=True)


model = nn.TransformerEncoder(new_layer(), 2, enable_nested_tensor=False)
x = torch.randn(2, 3, 8, requires_grad=True)


def check(index):
  block = model.layers[index]
  events = []

  def scale(layer, args, output):
    events.append(layer)
    return output * 2

  handle = block.register_forward_hook(scale)
  try:
    attention, projection, y = client.probe(model, index, x)
  finally:
    handle.remove()
  assert events == [block]
  assert attention is block.self_attn.out_proj.weight
  assert projection is block.linear1.weight
  reference = block(x) * 2
  assert torch.equal(y, reference)
  inputs = (attention, projection, x)
  actual = torch.autograd.grad(y.square().sum(), inputs)
  expected = torch.autograd.grad(reference.square().sum(), inputs)
  for a, b in zip(actual, expected, strict=True):
    assert torch.equal(a, b)


check(-1)
check(0)
original = model.layers[0]
replacement = new_layer()
assert client.replace(model, replacement) is original
assert model.layers[0] is replacement
assert dict(model.named_parameters())["layers.0.linear1.weight"] is replacement.linear1.weight
check(0)
model.layers[0] = nn.Identity()
try:
  client.probe(model, 0, x)
except TypeError as error:
  assert "TransformerEncoderLayer" in str(error), error
else:
  raise AssertionError("expected an invalid item to fail before its attributes were read")
