from pathlib import Path
import sys
import torch
from torch import nn

sys.path.insert(0, str(Path.cwd()))
import client

torch.set_num_threads(1)
torch.manual_seed(42)
words = nn.Module()
values = nn.Module()
values.embedding = nn.Linear(3, 4, bias=False)
ids = torch.tensor([0, 2, 0])
x = torch.randn(2, 3, requires_grad=True)
events = []


def scale(layer, args, output):
  events.append(layer)
  return output * 2


for size in (3, 5):
  words.embedding = nn.Embedding(size, 2)
  layers = [words.embedding, values.embedding]
  handles = [layer.register_forward_hook(scale) for layer in layers]
  try:
    events.clear()
    w, v, a, b = client.pair(words, values, ids, x)
    assert w is words.embedding.weight and v is values.embedding.weight
    assert events == layers
    expected_a = nn.functional.embedding(ids, w) * 2
    expected_b = nn.functional.linear(x, v) * 2
    assert torch.equal(a, expected_a) and torch.equal(b, expected_b)
    inputs = (w, v, x)
    actual = torch.autograd.grad(a.sum() + b.sum(), inputs)
    expected = torch.autograd.grad(expected_a.sum() + expected_b.sum(), inputs)
    for left, right in zip(actual, expected, strict=True):
      assert torch.equal(left, right)
  finally:
    for handle in handles:
      handle.remove()

try:
  client.pair(values, words, ids, x)
except TypeError as error:
  assert "embedding" in str(error)
else:
  raise AssertionError("a model with the wrong child passed")
