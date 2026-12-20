"""Check step counts, per-update rates, state and cross-host restarts."""

from contextlib import redirect_stdout
from io import StringIO
import math
import os
from pathlib import Path
import subprocess
import sys
from unittest.mock import patch

import torch
import torch.nn.functional as functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import load
from training_batches import shard_batches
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
state = root / "schedule.pt"
text = root / "schedule.txt"
data = b"A sample with short rows."
text.write_bytes(data)
base = dict(
  GOO_STEPS="17", GOO_DEVICE="cpu", GOO_CUDA_GRAPH="0", GOO_OPTIMIZER="adamw", GOO_SEED="42",
  GOO_LEARNING_RATE="2e-3", GOO_WARMUP_STEPS="4", GOO_DECAY_END="14", GOO_MIN_LEARNING_RATE="0.0002",
  GOO_CORPUS=str(text), GOO_CORPUS_FORMAT="text", GOO_SAMPLER="shuffle", GOO_SHUFFLE_BATCHES="2",
  GOO_CONTEXT="7", GOO_BATCH_SIZE="5", GOO_MICRO_BATCH_SIZE="2", GOO_CHUNK_CHARS="1",
  GOO_MODEL="default", GOO_PRECISION="fp32", GOO_WIDTH="16", GOO_HEADS="2", GOO_LAYERS="1",
  GOO_FF_WIDTH="32", GOO_VOCAB_SIZE="256", GOO_LOSS_LAYOUT="flat", GOO_TIMING="0",
  GOO_SAVE_STATE=str(state), GOO_SAVE_EVERY="4", GOO_RESUME="", GOO_CHECKPOINT="",
  GOO_EVAL_CORPUS="", GOO_EVAL_EVERY="0",
)


def rate(step):
  if step <= 4:
    return 0.0005 * step
  if step >= 14:
    return 0.0002
  return 0.0011 + 0.0009 * math.cos(math.pi * (step - 4) / 10)


def rejected(call, reason=""):
  with redirect_stdout(StringIO()) as output:
    try:
      call()
    except (AssertionError, RuntimeError, TypeError, OverflowError):
      assert reason in output.getvalue(), output.getvalue()
      return
  raise AssertionError("invalid schedule accepted")


def preview(api):
  for s in range(1, 20):
    assert math.isclose(api.learning_rate(s, 0.002, 4, 14, 0.0002), rate(s), rel_tol=1e-14)
    assert api.learning_rate(s, peak=0.1) == 0.1
  assert api.learning_rate(1, 0.1, decay_end=3) == 0.1
  assert api.learning_rate(2, 0.1, decay_end=3) == 0.05
  assert api.learning_rate(3, 0.1, decay_end=3) == 0
  assert api.learning_rate(2**80, 0.1, decay_end=3) == 0
  assert api.learning_rate(2, 0.5, warmup_steps=4) == 0.25
  assert api.learning_rate(5, 0.5, warmup_steps=4) == 0.5
  assert api.learning_rate(1, 0.25, 1, 2, 0.25) == 0.25
  for step in [0, -1, True, 0.5]:
    rejected(lambda: api.learning_rate(step, 0.1))
  for peak in [0.0, -1.0, math.inf, math.nan]:
    rejected(lambda: api.learning_rate(1, peak))
  for args in [
    (-1,), (2**32 + 1,), (0, 1), (4, 4), (4, 3), (4, 2**32 + 20),
    (1, 0, 0.1), (0, 2, -0.1), (0, 2, 0.2), (0, 2, math.nan),
  ]:
    rejected(lambda: api.learning_rate(1, 0.1, *args))
  print(api.__file__, "preview and invalid arguments passed", flush=True)


def run(options, executable=False):
  settings = {**base, **options}
  if native and executable:
    result = subprocess.run([native], env={**os.environ, **settings, "PYTHONPATH": str(root)},
      text=True, capture_output=True)
    assert result.returncode == 0, result.stdout + result.stderr
    return result.stdout
  with patch.dict(os.environ, settings), redirect_stdout(StringIO()) as output:
    bytecode.main()
  return output.getvalue()


def read():
  return torch.load(state, map_location="cpu", weights_only=True)


def observe(options, clipped):
  # Record the rate, accumulated gradients and resulting parameters at
  # the actual optimizer boundary. Loss pieces are recorded separately.
  updates, losses = [], []
  cross_entropy = functional.cross_entropy

  def capture_loss(scores, labels, **kwargs):
    value = cross_entropy(scores, labels, **kwargs)
    if torch.is_grad_enabled():
      losses.append(value.detach().clone())
    return value

  if clipped:
    original = ops.clipped_step

    def step(weight, gradient, lr, **kwargs):
      result = original(weight, gradient, lr, **kwargs)
      updates.append((lr, gradient.clone(), result.clone()))
      return result

    trace = patch.object(ops, "clipped_step", step)
  else:
    original = torch.optim.AdamW.step

    def step(optimizer, *args, **kwargs):
      group = optimizer.param_groups[0]
      result = original(optimizer, *args, **kwargs)
      for p in group["params"]:
        updates.append((group["lr"], p.grad.clone(), p.detach().clone()))
      return result

    trace = patch.object(torch.optim.AdamW, "step", step)
  with trace, patch.object(functional, "cross_entropy", capture_loss):
    out = run(options)
  assert "step 16  learning rate 0.0002" in out and "step 17  learning rate 0.0002" in out
  return updates, losses


def compare(sampler, clipped=False, bf16=False):
  options = dict(GOO_SAMPLER=sampler, GOO_PRECISION="bf16" if bf16 else "fp32")
  if clipped:
    options.update(GOO_OPTIMIZER="clipped_sgd", GOO_MODEL="kernel")
  updates, losses = observe(options, clipped)
  direct = read()
  assert direct["step"] == 17
  assert direct["settings"]["learning_rate"] == dict(
    peak=0.002, minimum=0.0002, decay_end=14, warmup_steps=4)
  torch.manual_seed(42)
  model = reference(256, 16, 2, 1, 32, clipped, 7)
  if not clipped:
    optimizer = torch.optim.AdamW(model.parameters(), lr=0.002)
  if sampler == "random":
    windows = torch.tensor(list(data)).unfold(0, 8, 1)
    windows[torch.randint(len(windows), (5,))]  # Sample the fixed probe first.
    batches = [windows[torch.randint(len(windows), (5,))] for _ in range(17)]
  else:
    stream = shard_batches([list(data)], sampler == "shuffle", context=7, batch_size=5, depth=2)
    batches = [next(stream)[1] for _ in range(17)]
    assert min(map(len, batches)) == 3
  for s, rows in enumerate(batches, start=1):
    model.zero_grad(set_to_none=True)
    for piece in rows.split(2):
      with torch.autocast("cpu", dtype=torch.bfloat16, enabled=bf16):
        scores = predict(model, piece[:, :-1], ordered_rms=clipped)
        total = functional.cross_entropy(scores.flatten(0, 1), piece[:, 1:].flatten(), reduction="sum")
        cost = total / (len(rows) * 7)
      torch.testing.assert_close(losses.pop(0), total.detach())
      cost.backward()
    if clipped:
      with torch.no_grad():
        for p in model.parameters():
          p.copy_(p - p.grad.clamp(-1, 1) * rate(s))
    else:
      optimizer.param_groups[0]["lr"] = rate(s)
      optimizer.step()
    for p in model.parameters():
      actual, grad, updated = updates.pop(0)
      assert math.isclose(actual, rate(s), rel_tol=1e-14)
      torch.testing.assert_close(grad, p.grad)
      torch.testing.assert_close(updated, p.detach())
  assert not updates and not losses
  torch.testing.assert_close(direct["model"], model.state_dict())
  if not clipped:
    torch.testing.assert_close(direct["optimizer"], optimizer.state_dict())
  run({**options, "GOO_STEPS": "2"})
  if not clipped:
    assert read()["optimizer"]["param_groups"][0]["lr"] == rate(2)
  more = {**options, "GOO_RESUME": str(state), "GOO_CHUNK_CHARS": "7"}
  run({**more, "GOO_STEPS": "7"}, executable=True)
  assert read()["step"] == 9
  run({**more, "GOO_STEPS": "8"})
  resumed = read()
  if sampler != "random":
    # The ASCII reader can hold a different number of unread bytes after
    # a chunk-size change. Compare its entire logical suffix as well as
    # the saved permutation, partial group, generator and every tensor.
    for saved in [direct, resumed]:
      cursor = saved["cursor"]
      pos = cursor.pop("reader")["position"]
      assert 0 <= pos <= len(data)
      pending = bytes(cursor.pop("queued").tolist()) + data[pos:]
      assert data.endswith(pending)
      cursor["suffix"] = pending
  exact(resumed, direct)
  print(sampler, clipped, bf16, "17 updates, gradients, losses and 2+7+8 restart passed", flush=True)


def invalid():
  run({"GOO_STEPS": "2"})
  initial = state.read_bytes()
  for key, value in [
    ("GOO_LEARNING_RATE", ""), ("GOO_LEARNING_RATE", "NaN"), ("GOO_LEARNING_RATE", "0"),
    ("GOO_LEARNING_RATE", "inf"), ("GOO_WARMUP_STEPS", "-1"), ("GOO_DECAY_END", "4"),
    ("GOO_DECAY_END", "2147483648"), ("GOO_MIN_LEARNING_RATE", "-1"),
    ("GOO_MIN_LEARNING_RATE", "0.5"), ("GOO_MIN_LEARNING_RATE", "NaN"),
  ]:
    rejected(lambda: run_invalid({key: value}), key)
    assert state.read_bytes() == initial
  rejected(lambda: run_invalid({"GOO_CUDA_GRAPH": "1"}), "GOO_CUDA_GRAPH=0")
  rejected(lambda: run_invalid({"GOO_DECAY_END": "0"}), "GOO_MIN_LEARNING_RATE")
  for key, value in [
    ("GOO_LEARNING_RATE", "0.001"), ("GOO_WARMUP_STEPS", "5"),
    ("GOO_DECAY_END", "15"), ("GOO_MIN_LEARNING_RATE", "0.0"),
  ]:
    rejected(lambda: run_invalid({key: value, "GOO_RESUME": str(state)}), "settings")
    assert state.read_bytes() == initial
  saved = read()
  saved["optimizer"]["param_groups"][0]["lr"] = 0.1
  torch.save(saved, state)
  before = state.read_bytes()
  rejected(lambda: run_invalid({"GOO_RESUME": str(state)}), "optimizer learning rate")
  assert state.read_bytes() == before
  print("schedule, restart and saved rate diagnostics passed", flush=True)


def run_invalid(options):
  with patch.dict(os.environ, {**base, **options}):
    bytecode.main()


for api in apis:
  preview(api)
compare("random")
compare("shuffle", bf16=True)
if ops:
  compare("stream", clipped=True)
  compare("shuffle", clipped=True, bf16=True)
invalid()
