"""Compare the Goo training package to an independent PyTorch training step."""

from contextlib import redirect_stdout
import copy
import gc
import importlib.util
from io import StringIO
import os
from pathlib import Path
import sys
from unittest.mock import patch

import torch
from torch import nn
import torch.nn.functional as functional


def kernel_control(model, device):
  # Recreate the architecture independently and use only PyTorch operators.
  vocab_size = model["tokens"].num_embeddings
  baseline = nn.ModuleDict({
    "tokens": nn.Embedding(vocab_size, 32),
    "positions": nn.Embedding(16, 32),
    "layer": nn.TransformerEncoderLayer(
      32, 4, dim_feedforward=64, dropout=0.0,
      activation=lambda t: t.relu().square(), batch_first=True,
    ),
    "norm": nn.RMSNorm(32, eps=1e-5),
    "head": nn.Linear(32, vocab_size),
  }).to(device)
  baseline.load_state_dict(model.state_dict(), strict=True)
  return baseline


def reference(model, x, *, ordered=False):
  length = x.shape[1]
  positions = torch.arange(length, device=x.device)
  hidden = model["tokens"](x) + model["positions"](positions)
  mask = nn.Transformer.generate_square_subsequent_mask(length, device=x.device)
  state = model["layer"](hidden, src_mask=mask)
  norm = model["norm"]
  if ordered:
    # AdamW amplifies tiny differences in near-zero attention bias gradients.
    # Match the 32-wide tree for this comparison. The independent SGD test
    # exercises PyTorch's built-in RMSNorm, including its own summation order.
    assert state.size(-1) == 32
    parts = state.square()
    while parts.size(-1) > 1:
      left, right = parts.chunk(2, dim=-1)
      parts = left + right
    state = state * (parts / 32 + 1e-5).rsqrt() * norm.weight
  else:
    state = norm(state)
  return model["head"](state)


def check_autocast_exit(api, model, optimizer, x, y):
  device = x.device.type

  def interrupt(layer, inputs):
    assert torch.is_autocast_enabled(device)
    raise LookupError("interrupted forward pass")

  hook = model["head"].register_forward_pre_hook(interrupt)
  try:
    api.train_adamw(model, optimizer, x, y, True)
  except LookupError as error:
    assert str(error) == "interrupted forward pass"
  else:
    raise AssertionError("lost the Python exception")
  finally:
    hook.remove()
  assert not torch.is_autocast_enabled(device)
  assert all(parameter.grad is None for parameter in model.parameters())


def check_gradient_hook(api, model, x, y, bf16):
  # Register the hook in Goo, then run autograd after the factory returns.
  # The second parameter is a control for accidental global scaling.
  head = model["head"]

  def gradients():
    with torch.autocast(x.device.type, dtype=torch.bfloat16, enabled=bf16):
      loss = api.loss_for(model, x, y)
    return torch.autograd.grad(loss, (head.weight, head.bias))

  expected, bias = gradients()
  assert torch.count_nonzero(expected) > 0
  handle = api.scale_gradient(head.weight, 0.25)
  try:
    gc.collect()
    for _ in range(2):
      scaled, unchanged = gradients()
      torch.testing.assert_close(scaled, expected * 0.25)
      torch.testing.assert_close(unchanged, bias)
  finally:
    handle.remove()
  torch.testing.assert_close(gradients(), (expected, bias))
  print(x.device, "retained Goo gradient hook scaled one parameter and removal restored it")


def check_byte_sequences(api, device):
  raw = bytes(range(256))
  width = api.CONTEXT + 1
  expected = torch.tensor(list(raw), dtype=torch.long, device=device).unfold(0, width, 1)
  build = torch.frombuffer
  buffers = []

  def observe(data, *args, **kwargs):
    assert isinstance(data, bytearray) and bytes(data) == raw
    result = build(data, *args, **kwargs)
    assert result.dtype == torch.uint8 and result.numel() == len(raw)
    buffers.append(data)
    return result

  with patch.object(torch, "frombuffer", observe):
    rows = api.byte_sequences(raw, device)
  assert len(buffers) == 1
  buffers.pop()[:] = bytes(len(raw))
  gc.collect()
  assert rows.stride() == (1, 1)
  assert rows.untyped_storage().nbytes() == rows.element_size() * len(raw)
  torch.testing.assert_close(rows, expected, check_stride=True)
  torch.testing.assert_close(rows, api.sequences(list(raw), device))
  torch.testing.assert_close(api.byte_sequences(raw[:width], device), expected[:1])
  # Existing list callers can supply token IDs outside the byte range.
  values = [-1, *range(1, width - 1), 257]
  torch.testing.assert_close(api.sequences(values, device), torch.tensor([values], device=device))
  print(device, "packed byte windows matched all octets and retained independent ID storage")


def check_steps(api, device, kernels=None, *, bf16=False):
  torch.manual_seed(23)
  data = list("Three little birds sang together. 三只鸟".encode())
  rows = api.sequences(data, device)
  expected = [data[i:i + api.CONTEXT + 1] for i in range(len(data) - api.CONTEXT)]
  torch.testing.assert_close(rows, torch.tensor(expected, device=device))
  x, y = rows[:4, :-1], rows[:4, 1:]
  if kernels is None:
    model = api.create_model(device)
    baseline = copy.deepcopy(model)
  else:
    model = api.create_kernel_model(device, kernels)
    baseline = kernel_control(model, device)
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
  control = torch.optim.AdamW(baseline.parameters(), lr=0.003)
  assert all(param.device == rows.device for param in model.parameters())
  if bf16:
    check_autocast_exit(api, model, optimizer, x, y)
  check_gradient_hook(api, model, x, y, bf16)

  changed = x.clone()
  changed[:, -1] = (changed[:, -1] + 1) % 256
  with torch.no_grad():
    original = api.logits(model, x)
    modified = api.logits(model, changed)
    torch.testing.assert_close(original[:, :-1], modified[:, :-1])
    assert not torch.allclose(original[:, -1], modified[:, -1])

  losses = []
  for _ in range(3 if kernels is None else 5):
    control.zero_grad(set_to_none=True)
    with torch.autocast(rows.device.type, dtype=torch.bfloat16, enabled=bf16):
      scores = reference(baseline, x, ordered=kernels is not None)
      if bf16:
        assert scores.dtype == torch.bfloat16
      torch.testing.assert_close(api.logits(model, x), scores)
      expected_loss = functional.cross_entropy(scores.transpose(1, 2), y)
    expected_loss.backward()
    control.step()
    if bf16:
      actual = api.train_adamw(model, optimizer, x, y, True)
      assert not torch.is_autocast_enabled(rows.device.type)
    else:
      actual = api.train_step(model, optimizer, x, y)
    assert actual.grad_fn is None and actual.dtype == torch.float32
    torch.testing.assert_close(actual, expected_loss)
    losses.append(actual.item())
    for name, parameter in model.named_parameters():
      other = baseline.get_parameter(name)
      assert parameter.grad is not None and torch.isfinite(parameter.grad).all()
      assert parameter.dtype == parameter.grad.dtype == torch.float32
      torch.testing.assert_close(parameter.grad, other.grad)
      torch.testing.assert_close(parameter, other)
  assert losses[-1] < losses[0]
  precision = "bf16" if bf16 else "fp32"
  print(device, precision, "matched logits, loss, gradients and weights for", len(losses), "AdamW steps", losses)
  return model, x


def check_settings(api):
  defaults = {
    "GOO_DEVICE": "cpu",
    "GOO_CUDA_GRAPH": "0",
    "GOO_MODEL": "default",
    "GOO_OPTIMIZER": "adamw",
    "GOO_PRECISION": "fp32",
    "GOO_STEPS": "1",
    "GOO_TIMING": "0",
    "GOO_CORPUS": "",
    "GOO_CORPUS_FORMAT": "text",
    "GOO_SEED": "42",
    "GOO_SAMPLER": "random",
    "GOO_CHECKPOINT": "",
    "GOO_RESUME": "",
    "GOO_SAVE_STATE": "",
    "GOO_SAVE_EVERY": "0",
    "GOO_VOCAB_SIZE": "256",
    "GOO_LOSS_LAYOUT": "sequence",
    "GOO_EVAL_CORPUS": "",
    "GOO_EVAL_EVERY": "0",
  }
  for name, value in [
    ("GOO_CUDA_GRAPH", "1"),
    ("GOO_CUDA_GRAPH", "on"),
    ("GOO_MODEL", "unknown"),
    ("GOO_OPTIMIZER", "unknown"),
    ("GOO_LOSS_LAYOUT", "fast"),
    ("GOO_PRECISION", "unknown"),
    ("GOO_SAMPLER", "unknown"),
    ("GOO_CORPUS_FORMAT", "unknown"),
    ("GOO_TIMING", "yes"),
    ("GOO_STEPS", "0"),
    ("GOO_STEPS", "4294967297"),
  ]:
    output = StringIO()
    with patch.dict(os.environ, {**defaults, name: value}), redirect_stdout(output):
      try:
        api.main()
      except AssertionError:
        assert name in output.getvalue()
      else:
        raise AssertionError((name, value))


def check(path, device="cpu", checkpoint=None, native_checkpoint=None, *, kernels=None):
  spec = importlib.util.spec_from_file_location("byte_lm", path)
  api = importlib.util.module_from_spec(spec)
  spec.loader.exec_module(api)
  torch.set_num_threads(1)
  check_byte_sequences(api, device)
  if path.suffix == ".pyc" and kernels is None:
    check_settings(api)
  model, x = check_steps(api, device, kernels, bf16=os.getenv("GOO_PRECISION") == "bf16")
  if checkpoint is not None:
    state = torch.load(checkpoint, map_location=device, weights_only=True)
    model.load_state_dict(state, strict=True)
    assert torch.isfinite(api.logits(model, x)).all()
    if native_checkpoint is not None:
      native = torch.load(native_checkpoint, map_location=device, weights_only=True)
      torch.testing.assert_close(native, state)
      difference = max((native[name] - value).abs().max().item() for name, value in state.items())
      print(device, "matched", len(state), "checkpoint tensors, max difference", difference)


if __name__ == "__main__":
  kernels = None
  if sys.argv[-1] == "--kernels":
    import train_ops as kernels
    sys.argv.pop()
  check(Path(sys.argv[1]), *sys.argv[2:], kernels=kernels)
