"""Compare full-gradient clipping with direct optimizer and kernel updates."""

from contextlib import redirect_stdout
from copy import deepcopy
from io import StringIO
import math
import os
from pathlib import Path
import re
import subprocess
import sys
from unittest.mock import patch

import torch
from torch import nn
import torch.nn.functional as functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import load
from transformer_reference import exact, predict, reference

root = Path(sys.argv[1]).resolve().parent
native = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
bytecode = load("byte_lm", sys.argv[1])
apis = [bytecode]
ops = None
if native:
  sys.path.insert(0, str(root))
  ops = load("train_ops", root / "train_ops.so")
  sys.modules["train_ops"] = ops
  apis.append(load("byte_lm", root / "ext/byte_lm.so"))
torch.set_num_threads(1)


def optimizer(model):
  # The embedding is deliberately outside both groups. Even a large
  # accumulated gradient there must leave the optimizer's norm intact.
  rest = [p for name, p in model.named_parameters()
    if name not in {"tokens.weight", "head.bias"}]
  return torch.optim.AdamW([{"params": rest}, {"params": [model["head"].bias], "lr": 0.001}], lr=0.003)


def compare(api, kind, bf16):
  kernel = kind != "adamw"
  config = dict(vocab_size=67, context=9, width=24, heads=3, layers=2, ff_width=57, tie_embeddings=True)
  torch.manual_seed(301)
  model = api.create_kernel_transformer("cpu", ops, config) if kernel else api.create_transformer("cpu", config)
  torch.manual_seed(301)
  control = reference(kernel=kernel, **config)
  for net in [model, control]:
    net["positions"].weight.requires_grad_(False)
    net["head"].bias.register_hook(lambda grad: grad * 200)
  api.set_micro_batch_size(model, 3)
  if not kernel:
    for net in [model, control]:
      net["tokens"].weight.register_hook(lambda grad: grad * 5000)
    actual, expected = optimizer(model), optimizer(control)
  assert api.last_grad_norm(model) is None
  for limit in [0.5, 5.0, 1000.0, 0.0]:
    api.set_max_grad_norm(model, limit)
    assert api.last_grad_norm(model) is None
    data = torch.randint(67, (7, 10))
    x, y = data[:, :-1], data[:, 1:].clone()
    y[3:6] = -100
    count = y.ne(-100).sum()
    if kernel:
      control.zero_grad(set_to_none=True)
    else:
      expected.zero_grad(set_to_none=True)
    losses = []
    for inputs, labels in zip(x.split(3), y.split(3), strict=True):
      with torch.autocast("cpu", dtype=torch.bfloat16, enabled=bf16):
        scores = predict(control, inputs, ordered_rms=kernel)
        piece = functional.cross_entropy(scores.transpose(1, 2), labels, reduction="sum") / count
      piece.backward()
      losses.append(piece.detach())
    selected = list(control.parameters()) if kernel else [
      p for group in expected.param_groups for p in group["params"]]
    if limit:
      wanted = nn.utils.clip_grad_norm_(selected, limit, error_if_nonfinite=True)
      assert (wanted > limit) == (limit < 1000)
      if limit == 5:
        assert control["head"].bias.grad.abs().max() > 1
    if kernel:
      with torch.no_grad():
        for p in selected:
          if p.grad is not None:
            p.copy_(p - 0.125 * p.grad.clamp(-1, 1))
      update = api.train_clipped_fused if kind == "fused" else api.train_clipped_sgd
      loss = update(model, ops, x, y, 0.125, bf16)
    else:
      expected.step()
      loss = api.train_adamw(model, actual, x, y, bf16)
      torch.testing.assert_close(actual.state_dict(), expected.state_dict())
    torch.testing.assert_close(loss, sum(losses))
    norm = api.last_grad_norm(model)
    if limit:
      assert norm.ndim == 0 and not norm.requires_grad
      torch.testing.assert_close(norm, wanted)
      api.generate(model, x[:1], 2)
      assert api.last_grad_norm(model) is norm
    else:
      assert norm is None
    assert model["tokens"].weight is model["head"].weight
    for name, p in model.named_parameters():
      other = control.get_parameter(name)
      torch.testing.assert_close(p.grad, other.grad)
      torch.testing.assert_close(p, other)
  print(api.__file__, kind, "bf16" if bf16 else "fp32", "matched PyTorch after uneven accumulation", flush=True)


def failures(api, kind):
  torch.manual_seed(91)
  model = api.create_model()
  opt = torch.optim.AdamW(model.parameters())
  data = torch.arange(40).reshape(5, 8)
  x, y = data[:, :-1], data[:, 1:]

  def update():
    if kind == "adamw":
      return api.train_step(model, opt, x, y)
    step = api.train_clipped_fused if kind == "fused" else api.train_clipped_sgd
    return step(model, ops, x, y, 0.05, False)

  api.set_max_grad_norm(model, 0.25)
  update()
  norm = api.last_grad_norm(model)
  assert norm is not None
  for bad in [-1.0, math.inf, -math.inf, math.nan]:
    try:
      api.set_max_grad_norm(model, bad)
    except ValueError as error:
      assert "finite nonnegative" in str(error)
      assert api.last_grad_norm(model) is norm
    else:
      raise AssertionError(bad)
  initial = deepcopy((model.state_dict(), opt.state_dict()))
  for value in [math.inf, math.nan]:
    hook = model["head"].bias.register_hook(lambda grad: grad * value)
    try:
      update()
    except RuntimeError as error:
      assert "non-finite" in str(error), str(error)
    else:
      raise AssertionError("nonfinite norm updated model")
    finally:
      hook.remove()
    exact(initial, (model.state_dict(), opt.state_dict()))
    assert api.last_grad_norm(model) is None
  assert update().isfinite()
  assert api.last_grad_norm(model).isfinite()
  assert "goo_last_grad_norm" not in model.state_dict()
  print(api.__file__, kind, "nonfinite update rejected before weight or optimizer writes", flush=True)


for api in apis:
  for kind in ["adamw", "fused", "positional"] if ops else ["adamw"]:
    for bf16 in [False, True]:
      compare(api, kind, bf16)
    failures(api, kind)


state = root / "clip_state.pt"
clean = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
clean.update(PYTHONPATH=str(root), GOO_DEVICE="cpu", GOO_SEED="42", GOO_CONTEXT="8",
  GOO_BATCH_SIZE="5", GOO_MICRO_BATCH_SIZE="3", GOO_STEPS="17", GOO_SAMPLER="shuffle",
  GOO_TIE_EMBEDDINGS="1", GOO_SAVE_STATE=str(state), GOO_LEARNING_RATE="0.002",
  GOO_WARMUP_STEPS="3", GOO_DECAY_END="17", GOO_MIN_LEARNING_RATE="0.0002")


def train(executable=False, **options):
  settings = {**clean, **options}
  if executable and native:
    result = subprocess.run([native], text=True, capture_output=True, env=settings)
    assert result.returncode == 0, result.stdout + result.stderr
    return result.stdout
  out = StringIO()
  with patch.dict(os.environ, settings, clear=True), redirect_stdout(out):
    bytecode.main()
  return out.getvalue()


def read():
  return torch.load(state, weights_only=True)


def restart(limit, clipped=False):
  options = dict(GOO_MAX_GRAD_NORM=limit)
  if clipped:
    options.update(GOO_MODEL="kernel", GOO_OPTIMIZER="clipped_sgd", GOO_PRECISION="bf16")
  output = train(**options)
  expected = read()
  reports = re.findall(r"step (\d+)  gradient norm (\S+)", output)
  if limit == "0":
    assert "max_grad_norm" not in expected["settings"] and not reports
    options.pop("GOO_MAX_GRAD_NORM")
  else:
    assert type(expected["settings"]["max_grad_norm"]) is float
    assert expected["settings"]["max_grad_norm"] == float(limit)
    assert [int(step) for step, _ in reports] == [16, 17]
    assert all(math.isfinite(float(value)) and float(value) > float(limit) for _, value in reports)
  train(clipped, GOO_STEPS="6", **options)
  resumed = train(not clipped, GOO_RESUME=str(state), GOO_STEPS="11", **options)
  assert re.findall(r"step (\d+)  gradient norm (\S+)", resumed) == reports
  exact(read(), expected)
  for api in apis:
    loaded = api.load_checkpoint(str(state))
    assert api.last_grad_norm(loaded) is None
    assert api.model_config(loaded)["tie_embeddings"] is True
  print("exact cross-host restart", options, flush=True)


def reject(options, fragment):
  out = StringIO()
  before = state.read_bytes()
  with patch.dict(os.environ, {**clean, **options}, clear=True), redirect_stdout(out):
    try:
      bytecode.main()
    except (RuntimeError, AssertionError):
      assert fragment in out.getvalue(), out.getvalue()
      assert state.read_bytes() == before
      return
  raise AssertionError(options)


restart("0")
restart("0.125")
if ops:
  restart("0.125", True)
with patch.object(nn, "Embedding", side_effect=LookupError("allocated before validation")):
  for bad in ["-1", "bad", "", "inf", "-inf", "NaN", "1e400"]:
    reject({"GOO_MAX_GRAD_NORM": bad}, "GOO_MAX_GRAD_NORM")
  reject({"GOO_MAX_GRAD_NORM": "1", "GOO_CUDA_GRAPH": "1"}, "GOO_CUDA_GRAPH=0")
train(GOO_MAX_GRAD_NORM="1", GOO_STEPS="1")
with patch.object(nn.Module, "load_state_dict", side_effect=LookupError("assigned before validation")):
  for override in [{}, {"GOO_MAX_GRAD_NORM": "0.1"}]:
    reject({"GOO_RESUME": str(state), **override}, "settings")
  for bad in [True, 1]:
    changed = read()
    changed["settings"]["max_grad_norm"] = bad
    torch.save(changed, state)
    reject({"GOO_RESUME": str(state), "GOO_MAX_GRAD_NORM": "1"}, "gradient norm limit")
print("rejected invalid flags, graph capture and changed or mistyped restart values", flush=True)
