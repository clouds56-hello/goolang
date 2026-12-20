"""Consume a Goo library's predictor and collator through a second Goo package."""

from pathlib import Path
import sys
import torch
from torch import nn

sys.path.insert(0, str(Path.cwd()))
import client

torch.set_num_threads(1)
torch.manual_seed(42)
model = client.create()
assert isinstance(model, nn.Module)
assert client.weight(model) is model.output.weight
rows = [torch.tensor([0, 3, 4]), torch.tensor([1, 2])]
events = []


def observe(layer, args, output):
  events.append(layer)
  if layer is model:
    return {"logits": output["logits"] * 2}


def check():
  children = list(model.children())
  handles = [layer.register_forward_hook(observe) for layer in [*children, model]]
  try:
    events.clear()
    weight, invoked, direct = client.run(model, rows)
    assert events == [*children, model, *children]
    assert weight is model.embedding.weight
    assert invoked.shape == (2, 3, 256)
    assert torch.equal(invoked, direct * 2)
    params = tuple(model.parameters())
    actual = torch.autograd.grad(invoked.sum(), params)
    expected = torch.autograd.grad((direct * 2).sum(), params)
    for left, right in zip(actual, expected, strict=True):
      assert torch.equal(left, right)
  finally:
    for handle in handles:
      handle.remove()


check()
model.embedding = nn.Embedding(256, 32)
model.output = nn.Sequential(model.output)
check()
try:
  client.weight(model)
except AttributeError:
  pass
else:
  raise AssertionError("expected a missing weight on Sequential")

handle = model.register_forward_hook(lambda *args: {"logits": "invalid"})
try:
  client.run(model, rows)
except TypeError as error:
  assert "Tensor" in str(error), error
else:
  raise AssertionError("expected the checked model call to reject invalid logits")
finally:
  handle.remove()
check()
