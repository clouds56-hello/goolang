"""Check contiguous token losses against independent PyTorch computations."""

import copy
import importlib.util
from pathlib import Path
import sys
from unittest.mock import patch

import torch
import torch.nn.functional as functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from byte_lm import kernel_control, reference


def load_api(path):
  spec = importlib.util.spec_from_file_location("byte_lm", path)
  api = importlib.util.module_from_spec(spec)
  spec.loader.exec_module(api)
  return api


def rejected(fn, *args):
  try:
    fn(*args)
  except (AssertionError, RuntimeError):
    return
  raise AssertionError("invalid shape or layout was accepted")


def shape_checks(api):
  torch.manual_seed(41)
  model = api.create_token_model("cpu", 4096)
  other = copy.deepcopy(model)
  params = list(model.state_dict())
  produced = []
  captured = []
  original = functional.cross_entropy

  def watch(layer, args, output):
    produced.append(output)

  def record(scores, targets, **kwargs):
    captured.append((scores, targets))
    return original(scores, targets, **kwargs)

  handle = model["head"].register_forward_hook(watch)
  try:
    with patch.object(functional, "cross_entropy", record):
      for batch, length in [(1, 1), (3, 7), (16, 16)]:
        ids = torch.randint(4096, (batch, length + 1))
        x, y = ids[:, :-1], ids[:, 1:]
        if batch > 1:
          assert not y.is_contiguous()
        api.set_loss_layout(model, "flat")
        rejected(api.set_loss_layout, model, "fast")
        actual = api.loss_for(model, x, y)
        output = produced.pop()
        scores, labels = captured.pop()
        assert scores.shape == (batch * length, 4096) and scores.is_contiguous()
        assert scores.data_ptr() == output.data_ptr()
        assert labels.shape == (batch * length,) and torch.equal(labels.view_as(y), y)
        expected = original(output.transpose(1, 2), y)
        torch.testing.assert_close(actual, expected)
        a = torch.autograd.grad(actual, output)[0]
        b = torch.autograd.grad(expected, output)[0]
        torch.testing.assert_close(a, b)
        for sequence in [other, model]:
          if sequence is model:
            api.set_loss_layout(model, "sequence")
          torch.testing.assert_close(api.loss_for(sequence, x, y), expected, atol=0, rtol=0)
          assert captured.pop()[0].shape == (batch, 4096, length)
    api.set_loss_layout(model, "flat")
    assert list(model.state_dict()) == params
    x = torch.arange(12).view(2, 6)
    rejected(api.loss_for, model, x, x.t())
    rejected(api.loss_for, model, x, x.flatten())
    y = x.clone()
    y[0, 0] = -100
    expected = original(reference(other, x).transpose(1, 2), y)
    torch.testing.assert_close(api.loss_for(model, x, y), expected)
  finally:
    handle.remove()
  print(api.__file__, "verified shared logits, shifted labels, shape checks and model isolation", flush=True)


def optimizer_checks(api, ops, kernel, clipped, bf16):
  torch.manual_seed(137)
  vocab = 1024
  if kernel:
    model = api.create_token_kernel_model("cpu", ops, vocab)
    baseline = kernel_control(model, "cpu")
  else:
    model = api.create_token_model("cpu", vocab)
    baseline = copy.deepcopy(model)
  api.set_loss_layout(model, "flat")
  if not clipped:
    optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
    control = torch.optim.AdamW(baseline.parameters(), lr=0.003)
  for batch in [16, 3]:
    ids = torch.randint(vocab, (batch, 17))
    x, y = ids[:, :-1], ids[:, 1:]
    baseline.zero_grad(set_to_none=True)
    with torch.autocast("cpu", dtype=torch.bfloat16, enabled=bf16):
      logits = reference(baseline, x, ordered=kernel)
      loss = functional.cross_entropy(logits.reshape(-1, vocab), y.reshape(-1))
    loss.backward()
    if clipped:
      with torch.no_grad():
        for p in baseline.parameters():
          p.copy_(p - p.grad.clamp(-1, 1) * 0.1)
      actual = api.train_clipped_sgd(model, ops, x, y, 0.1, bf16)
    else:
      control.step()
      actual = api.train_adamw(model, optimizer, x, y, bf16)
      torch.testing.assert_close(optimizer.state_dict(), control.state_dict())
    torch.testing.assert_close(actual, loss)
    for name, p in model.named_parameters():
      other = baseline.get_parameter(name)
      torch.testing.assert_close(p.grad, other.grad)
      torch.testing.assert_close(p, other)


torch.set_num_threads(1)
root = Path(sys.argv[1]).resolve().parent
apis = [load_api(sys.argv[1])]
ops = None
if len(sys.argv) > 2:
  sys.path.insert(0, str(root))
  import train_ops as ops
  apis.append(load_api(root / "ext/byte_lm.so"))
for api in apis:
  shape_checks(api)
  count = 0
  for kernel in [False, True]:
    for clipped in [False, True]:
      if (kernel or clipped) and ops is None:
        continue
      for bf16 in [False, True]:
        optimizer_checks(api, ops, kernel, clipped, bf16)
        count += 1
  print(api.__file__, count, "optimizer comparisons on full and partial batches passed", flush=True)
