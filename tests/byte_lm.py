"""Compare the Goo training package to an independent PyTorch training step."""

import copy
import importlib.util
from pathlib import Path
import sys

import torch
from torch import nn
import torch.nn.functional as functional


def reference(model, x):
  length = x.shape[1]
  positions = torch.arange(length, device=x.device)
  hidden = model["tokens"](x) + model["positions"](positions)
  mask = nn.Transformer.generate_square_subsequent_mask(length, device=x.device)
  state = model["layer"](hidden, src_mask=mask)
  return model["head"](model["norm"](state))


def check(path, device="cpu", checkpoint=None, native_checkpoint=None):
  spec = importlib.util.spec_from_file_location("byte_lm", path)
  api = importlib.util.module_from_spec(spec)
  spec.loader.exec_module(api)
  torch.set_num_threads(1)
  torch.manual_seed(23)
  data = list("Three little birds sang together. 三只鸟".encode())
  rows = api.sequences(data, device)
  expected = [data[i:i + api.CONTEXT + 1] for i in range(len(data) - api.CONTEXT)]
  torch.testing.assert_close(rows, torch.tensor(expected, device=device))
  x, y = rows[:4, :-1], rows[:4, 1:]
  model = api.create_model(device)
  baseline = copy.deepcopy(model)
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
  control = torch.optim.AdamW(baseline.parameters(), lr=0.003)
  assert all(param.device.type == device for param in model.parameters())

  changed = x.clone()
  changed[:, -1] = (changed[:, -1] + 1) % 256
  with torch.no_grad():
    original = api.logits(model, x)
    modified = api.logits(model, changed)
    torch.testing.assert_close(original[:, :-1], modified[:, :-1])
    assert not torch.allclose(original[:, -1], modified[:, -1])

  losses = []
  for _ in range(3):
    control.zero_grad(set_to_none=True)
    scores = reference(baseline, x)
    torch.testing.assert_close(api.logits(model, x), scores)
    expected_loss = functional.cross_entropy(scores.transpose(1, 2), y)
    expected_loss.backward()
    control.step()
    actual = api.train_step(model, optimizer, x, y)
    assert actual.grad_fn is None
    torch.testing.assert_close(actual, expected_loss)
    losses.append(actual.item())
    for name, parameter in model.named_parameters():
      other = baseline.get_parameter(name)
      assert parameter.grad is not None and torch.isfinite(parameter.grad).all()
      torch.testing.assert_close(parameter.grad, other.grad)
      torch.testing.assert_close(parameter, other)
  assert losses[-1] < losses[0]
  if checkpoint is not None:
    state = torch.load(checkpoint, map_location=device, weights_only=True)
    model.load_state_dict(state, strict=True)
    assert torch.isfinite(api.logits(model, x)).all()
    if native_checkpoint is not None:
      native = torch.load(native_checkpoint, map_location=device, weights_only=True)
      torch.testing.assert_close(native, state)
      difference = max((native[name] - value).abs().max().item() for name, value in state.items())
      print(device, "matched", len(state), "checkpoint tensors, max difference", difference)
  print(device, "matched logits, loss, gradients and weights for three steps", losses)


if __name__ == "__main__":
  check(Path(sys.argv[1]), *sys.argv[2:])
