"""Check that splitting rows preserves a single weighted training update."""

from contextlib import redirect_stdout
from copy import deepcopy
from io import StringIO
import os
from pathlib import Path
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


def rejected(call):
  try:
    call()
  except (AssertionError, RuntimeError, TypeError, OverflowError):
    return
  raise AssertionError("invalid batch or limit accepted")


def objective(model, x, y, kernel, flat, bf16):
  with torch.autocast("cpu", dtype=torch.bfloat16, enabled=bf16):
    logits = predict(model, x, ordered_rms=kernel)
    if flat:
      return functional.cross_entropy(logits.flatten(0, 1), y.flatten(), reduction="none")
    return functional.cross_entropy(logits.transpose(1, 2), y, reduction="none").flatten()


def compare(api, kernel, clipped, flat, bf16):
  config = dict(vocab_size=67, width=24, heads=3, layers=2, ff_width=57, context=9)
  torch.manual_seed(201)
  if kernel:
    model = api.create_kernel_transformer("cpu", ops, config)
  else:
    model = api.create_transformer("cpu", config)
  api.set_loss_layout(model, "flat" if flat else "sequence")
  api.set_micro_batch_size(model, 3)
  torch.manual_seed(201)
  control = reference(**config, kernel=kernel)
  exact(model.state_dict(), control.state_dict())
  if clipped:
    # Make clipping observable and check that it uses the accumulated gradient.
    api.scale_gradient(model["head"].weight, 256.0)
    control["head"].weight.register_hook(lambda grad: grad * 256)
  else:
    optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
    expected = torch.optim.AdamW(control.parameters(), lr=0.003)
  sizes = []
  model["tokens"].register_forward_pre_hook(lambda layer, args: sizes.append(len(args[0])))
  for step, rows in enumerate([8, 5, 2], start=1):
    ids = torch.randint(config["vocab_size"], (rows, config["context"] + 1))
    x, y = ids[:, :-1], ids[:, 1:].clone()
    if rows >= 5:
      y[0, :4] = -100
      y[-1, 1:] = -100
      if rows == 8:
        y[3:6] = -100
    control.zero_grad(set_to_none=True)
    valid = int((y != -100).sum())
    losses = []
    for a, b in zip(x.split(3), y.split(3), strict=True):
      cost = objective(control, a, b, kernel, flat, bf16).sum() / valid
      cost.backward()
      losses.append(cost.detach())
    wanted = sum(losses)
    if clipped:
      assert control["head"].weight.grad.abs().max() > 1
      with torch.no_grad():
        for p in control.parameters():
          p.copy_(p - 0.125 * p.grad.clamp(-1, 1))
      loss = api.train_clipped_fused(model, ops, x, y, 0.125, bf16)
    else:
      expected.step()
      loss = api.train_adamw(model, optimizer, x, y, bf16)
      assert all(state["step"].item() == step for state in optimizer.state.values())
      torch.testing.assert_close(optimizer.state_dict(), expected.state_dict())
    assert sizes == [len(a) for a in x.split(3)]
    sizes.clear()
    assert loss.ndim == 0 and not loss.requires_grad
    torch.testing.assert_close(loss, wanted)
    for name, p in model.named_parameters():
      other = control.get_parameter(name)
      torch.testing.assert_close(p.grad, other.grad)
      torch.testing.assert_close(p, other)


def full_batch(api, bf16):
  torch.manual_seed(205)
  model = api.create_model("cpu")
  direct = deepcopy(model)
  ids = torch.randint(256, (11, 17))
  x, y = ids[:, :-1], ids[:, 1:].clone()
  y[:4] = -100
  y[5:8, :5] = -100
  y[-1, 2:] = -100
  # Use SGD to compare parameter updates without adaptive rescaling of
  # near-zero gradients. The separate AdamW check covers optimizer state.
  def train(m):
    return api.train_adamw(m, torch.optim.SGD(m.parameters(), lr=0.25), x, y, bf16)

  api.set_micro_batch_size(model, 4)
  a = train(model)
  b = train(direct)
  tolerance = dict(atol=0.002, rtol=0.02) if bf16 else dict(atol=1e-6, rtol=1e-5)
  torch.testing.assert_close(a, b, **tolerance)
  for p, q in zip(model.parameters(), direct.parameters(), strict=True):
    torch.testing.assert_close(p.grad, q.grad, **tolerance)
    torch.testing.assert_close(p, q, **tolerance)
  y.fill_(-100)
  for m in [model, direct]:
    assert train(m).isnan()
    assert all(not p.grad.count_nonzero() for p in m.parameters())


def failure(api):
  model = api.create_model("cpu")
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
  x = torch.arange(40).reshape(8, 5)
  y = x + 1
  for value in [-1, 4097, 2**32, True, 1.5]:
    rejected(lambda: api.set_micro_batch_size(model, value))
  api.set_micro_batch_size(model, 3)
  rejected(lambda: api.train_step(model, optimizer, x, y[:-1]))
  rejected(lambda: api.train_step(model, optimizer, x, y.T))
  before = deepcopy(model.state_dict())
  seen = []

  def interrupt(layer, args):
    seen.append(len(args[0]))
    if len(seen) == 2:
      raise LookupError("stop second piece")

  hook = model["tokens"].register_forward_pre_hook(interrupt)
  try:
    api.train_adamw(model, optimizer, x, y, True)
  except LookupError as error:
    assert "second piece" in str(error)
  else:
    raise AssertionError("missing forward failure")
  hook.remove()
  assert seen == [3, 3] and not optimizer.state and not torch.is_autocast_enabled("cpu")
  exact(model.state_dict(), before)
  assert all(p.grad is not None for p in model.parameters())

  gradients = []

  def stop_backward(grad):
    gradients.append(grad.shape)
    if len(gradients) == 2:
      raise ArithmeticError("stop second backward")

  hook = model["head"].weight.register_hook(stop_backward)
  try:
    api.train_step(model, optimizer, x, y)
  except ArithmeticError as error:
    assert "second backward" in str(error)
  else:
    raise AssertionError("missing backward failure")
  finally:
    hook.remove()
  assert len(gradients) == 2 and not optimizer.state
  exact(model.state_dict(), before)
  api.set_micro_batch_size(model, 0)
  baseline = api.create_model("cpu")
  baseline.load_state_dict(before)
  expected = torch.optim.AdamW(baseline.parameters(), lr=0.003)
  exact(api.train_step(model, optimizer, x, y), api.train_step(baseline, expected, x, y))
  exact(model.state_dict(), baseline.state_dict())
  exact(optimizer.state_dict(), expected.state_dict())


for api in apis:
  failure(api)
  combinations = 0
  for bf16 in [False, True]:
    full_batch(api, bf16)
    for flat in [False, True]:
      for kernel in [False, True]:
        for clipped in [False, True]:
          if (kernel or clipped) and ops is None:
            continue
          compare(api, kernel, clipped, flat, bf16)
          combinations += 1
  print(api.__file__, "weighted comparisons", combinations, "full batches and cleanup passed", flush=True)


corpus = root / "accumulate.txt"
valid = root / "validate.txt"
state = root / "accumulated.pt"
corpus.write_text("abcdefgh" * 4, encoding="utf-8")
valid.write_text("a new example to predict", encoding="utf-8")
clean = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
base = dict(GOO_DEVICE="cpu", GOO_STEPS="7", GOO_SAVE_STATE=str(state), GOO_SAVE_EVERY="2",
  GOO_CONTEXT="7", GOO_BATCH_SIZE="7", GOO_MICRO_BATCH_SIZE="3", GOO_CORPUS=str(corpus),
  GOO_CHUNK_CHARS="1", GOO_EVAL_CORPUS=str(valid), GOO_EVAL_EVERY="2", GOO_SHUFFLE_BATCHES="3")


def run(extra, executable=False):
  env = {**clean, **base, **extra, "PYTHONPATH": str(root)}
  if executable and native:
    result = subprocess.run([native], env=env, text=True, capture_output=True)
    assert result.returncode == 0, result.stdout + result.stderr
    return result.stdout
  out = StringIO()
  with patch.dict(os.environ, env, clear=True), redirect_stdout(out):
    bytecode.main()
  return out.getvalue()


def check_training(sampler, kernel):
  extra = {"GOO_SAMPLER": sampler}
  if kernel:
    extra.update(GOO_MODEL="kernel", GOO_OPTIMIZER="clipped_sgd", GOO_LOSS_LAYOUT="flat",
      GOO_PRECISION="bf16")
  forwards, probes, evaluations, saves = [], [], [], []
  embed = nn.Embedding.forward
  save = torch.save

  def record(layer, tokens):
    if tokens.ndim == 2:
      assert tokens.shape[1] == 7
      if not layer.training:
        evaluations.append(len(tokens))
      elif torch.is_grad_enabled():
        forwards.append(len(tokens))
      else:
        probes.append(len(tokens))
    return embed(layer, tokens)

  def checkpoint(data, path):
    saves.append(data["step"])
    return save(data, path)

  with patch.object(nn.Embedding, "forward", record), patch.object(torch, "save", checkpoint):
    log = run(extra)
  assert saves == [2, 4, 6, 7]
  assert log.count(f"  {valid.stat().st_size - 1} tokens") == 4
  full = [3, 3, 1]
  assert forwards == full * 3 + (full if sampler == "random" else [3, 1]) + full * 3
  assert probes == full * 2
  assert max(evaluations) == 3 and sum(evaluations) == (valid.stat().st_size - 7) * 4
  direct = torch.load(state, weights_only=True)
  assert direct["settings"]["micro_batch_size"] == 3
  if not kernel:
    assert all(s["step"].item() == 7 for s in direct["optimizer"]["state"].values())
  run({**extra, "GOO_STEPS": "2"}, executable=kernel)
  saved = state.read_bytes()
  bad = {**extra, "GOO_RESUME": str(state)}
  for limit in ["1", "4", "7"]:
    rejected(lambda: run({**bad, "GOO_MICRO_BATCH_SIZE": limit}))
    assert state.read_bytes() == saved
  out = run({**extra, "GOO_STEPS": "5", "GOO_RESUME": str(state)}, executable=not kernel)
  assert "resuming training from step 2" in out
  exact(torch.load(state, weights_only=True), direct)
  print(sampler, kernel, "short pieces, bounded probes, validation and restart passed", flush=True)


for value in ["", "-1", "0", "1.5", "8", "4294967297", "x"]:
  rejected(lambda: run({"GOO_MICRO_BATCH_SIZE": value}))
run({"GOO_MICRO_BATCH_SIZE": "7"})
assert "micro_batch_size" not in torch.load(state, weights_only=True)["settings"]
check_training("random", False)
check_training("stream", False)
check_training("shuffle", bool(ops))
