"""Use the original Python architecture with no extra type declarations."""

from pathlib import Path
import sys
import torch
from torch import nn

sys.path.insert(0, str(Path.cwd()))
from host import BytePredictor
import client

torch.set_num_threads(1)
torch.manual_seed(42)
model = BytePredictor()
ids = torch.tensor([[1, 2, 1], [0, 3, 4]])
events = []


def scale(layer, args, result):
  events.append(layer)
  return result * 3


def check():
  events.clear()
  handle = model.embedding.register_forward_hook(scale)
  try:
    weight, output, direct, invoked = client.run(model, ids)
  finally:
    handle.remove()
  assert events == [model.embedding]
  assert weight is model.embedding.weight and output is model.output.weight
  expected = nn.functional.embedding(ids, weight)
  assert torch.equal(direct, expected) and torch.equal(invoked, expected * 3)
  grad = torch.autograd.grad((direct + invoked).sum(), weight)[0]
  reference = torch.autograd.grad((expected * 4).sum(), weight)[0]
  assert torch.equal(grad, reference)


check()
model.embedding = nn.Identity()
try:
  client.run(model, ids)
except TypeError as error:
  assert "embedding" in str(error) and "Embedding" in str(error), error
else:
  raise AssertionError("expected an incompatible layer to fail on read")
model.embedding = nn.Embedding(256, 32)
check()

block = nn.TransformerEncoderLayer(8, 2, dim_feedforward=16, dropout=0.0, batch_first=True)
attention, expansion = client.weights(block)
assert attention is block.self_attn.out_proj.weight
assert expansion is block.linear1.weight
x = torch.randn(2, 3, 8, requires_grad=True)
block(x).square().sum().backward()
assert attention.grad is not None and expansion.grad is not None
