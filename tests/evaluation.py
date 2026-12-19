"""Compare Goo validation with one independent prediction per byte."""

from contextlib import redirect_stdout
import importlib.util
from io import StringIO
import json
import math
import os
from pathlib import Path
import re
import subprocess
import sys
from unittest.mock import patch

import torch
import torch.nn.functional as F


root = Path(sys.argv[1]).resolve().parent
native = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
sys.path.insert(0, str(root))
import byte_lm

torch.set_num_threads(1)
valid = root / "validation.txt"
train = root / "training.txt"
samples = ["甲乙\r\nx", "a b c 训练", "A\rZ\nf", "🦉" * 7]
records = "".join(json.dumps({"body": s}, ensure_ascii=False) + "\r\n" for s in samples)
normalized = "".join(s.replace("\r\n", "\n").replace("\r", "\n") + "\n" for s in samples)


def reference(model, data):
  # Each forward sees exactly the prefix available for the next target.
  # Use PyTorch modules directly, including its independent RMSNorm.
  ids = torch.tensor(list(data))
  losses = []
  model.eval()
  with torch.no_grad():
    for index in range(1, len(ids)):
      x = ids[max(0, index - 16):index].unsqueeze(0)
      n = x.size(1)
      hidden = model["tokens"](x) + model["positions"](torch.arange(n))
      mask = torch.ones(n, n, dtype=torch.bool).triu(1)
      layer = model["layer"](hidden, src_mask=mask)
      logits = model["head"](model["norm"](layer))[:, -1, :]
      losses.append(F.cross_entropy(logits.double(), ids[index:index + 1]).item())
  return math.fsum(losses) / len(losses)


def check_module(api, kernels=None):
  torch.manual_seed(270)
  model = api.create_kernel_model("cpu", kernels) if kernels else api.create_model("cpu")
  x = torch.tensor([[1, 4, 2]])
  api.loss_for(model, x, x).backward()
  parameters = [(p, p.clone(), p.grad, p.grad.clone()) for p in model.parameters()]

  def preserved(action):
    model.train()
    model["layer"].eval()
    modes = [part.training for part in model.modules()]
    rng = torch.get_rng_state()
    with torch.enable_grad(), torch.autocast("cpu", dtype=torch.bfloat16):
      try:
        return action()
      finally:
        assert torch.is_grad_enabled() and torch.is_autocast_enabled("cpu")
        assert torch.equal(torch.get_rng_state(), rng)
        assert [part.training for part in model.modules()] == modes
        for p, value, grad, before in parameters:
          assert torch.equal(p, value)
          assert p.grad is grad and torch.equal(grad, before)

  calls = []

  def observe(module, args):
    assert not torch.is_grad_enabled() and not torch.is_autocast_enabled("cpu")
    assert not any(part.training for part in model.modules())
    torch.rand(1)
    calls.append(len(args[0]))

  for text, data, fmt in [
    ("abcdefghijklmnopq", b"abcdefghijklmnopq", "text"),
    ("1234" * 8 + "!", b"1234" * 8 + b"!", "text"),
    ("abc\r\n🐍训练" * 7, ("abc\n🐍训练" * 7).encode(), "text"),
    (records, normalized.encode(), "jsonl"),
  ]:
    valid.write_bytes(text.encode())
    target = reference(model, data)
    hook = model["tokens"].register_forward_pre_hook(observe)
    results = []
    try:
      for size in [1, 5, 65536]:
        calls.clear()
        report = preserved(lambda: api.evaluate(model, str(valid), fmt, "body", size))
        results.append(report)
        assert report["tokens"] == len(data) - 1
        assert report["batches"] == len(calls) == (len(data) - 1) // 16
        assert sum(calls) == len(data) - 16 and max(calls) <= 16
        assert math.isclose(report["loss"], target, abs_tol=2e-6), (report, target)
        assert math.isclose(report["perplexity"], math.exp(target), rel_tol=2e-6)
      assert results[0] == results[1] == results[2]
    finally:
      hook.remove()

  # An exception after a successful batch must restore all surrounding state.
  error = LookupError("validation failed in the model")

  def fail(module, args):
    observe(module, args)
    if len(calls) == 2:
      raise error

  calls.clear()
  hook = model["tokens"].register_forward_pre_hook(fail)
  try:
    preserved(lambda: api.evaluate(model, str(valid), "jsonl", "body", 5))
  except LookupError as caught:
    assert caught is error
  else:
    raise AssertionError("model exception was lost")
  finally:
    hook.remove()

  for text, fmt in [("too short", "text"), (records + "{}", "jsonl")]:
    valid.write_text(text, encoding="utf-8")
    try:
      with redirect_stdout(StringIO()) as output:
        preserved(lambda: api.evaluate(model, str(valid), fmt, "body", 5))
    except (AssertionError, RuntimeError) as exc:
      if api is byte_lm:
        assert "GOO_EVAL_CORPUS" in output.getvalue(), (exc, output.getvalue())
        if fmt == "jsonl":
          assert "line 5" in output.getvalue()
    else:
      raise AssertionError("invalid input was accepted")
  print(api.__file__, "kernel" if kernels else "default",
    "per-byte losses, counts, modes, RNG and gradients matched", flush=True)


check_module(byte_lm)
if native:
  import train_ops
  spec = importlib.util.spec_from_file_location("byte_lm", root / "ext/byte_lm.so")
  extension = importlib.util.module_from_spec(spec)
  spec.loader.exec_module(extension)
  check_module(extension)
  check_module(byte_lm, train_ops)
  check_module(extension, train_ops)


train.write_text("Bright stars shine across the sky. 星星\n" * 3, encoding="utf-8")
valid.write_text(records, encoding="utf-8")
checkpoint = root / "evaluated.pt"
options = {
  "GOO_DEVICE": "cpu",
  "GOO_MODEL": "default",
  "GOO_OPTIMIZER": "adamw",
  "GOO_PRECISION": "fp32",
  "GOO_CUDA_GRAPH": "0",
  "GOO_SAMPLER": "shuffle",
  "GOO_SEED": "42",
  "GOO_SHUFFLE_BATCHES": "3",
  "GOO_CORPUS_FORMAT": "text",
  "GOO_CORPUS": str(train),
  "GOO_TIMING": "0",
  "GOO_STEPS": "7",
  "GOO_CHUNK_CHARS": "3",
  "GOO_CHECKPOINT": "",
  "GOO_SAVE_STATE": str(checkpoint),
  "GOO_RESUME": "",
  "GOO_SAVE_EVERY": "3",
  "GOO_VOCAB_SIZE": "256",
  "GOO_LOSS_LAYOUT": "sequence",
  "GOO_EVAL_CORPUS": str(valid),
  "GOO_EVAL_FORMAT": "jsonl",
  "GOO_EVAL_TEXT_FIELD": "body",
  "GOO_EVAL_EVERY": "3",
}


def train_run(changes, use_native=False):
  env = {**options, **changes}
  if native and use_native:
    result = subprocess.run([native], env={**os.environ, **env, "PYTHONPATH": str(root)},
      text=True, capture_output=True)
    assert result.returncode == 0, result.stdout + result.stderr
    output = result.stdout
  else:
    with patch.dict(os.environ, env), redirect_stdout(StringIO()) as out:
      byte_lm.main()
    output = out.getvalue()
  reports = re.findall(r"step (\d+)  validation loss ([\d.]+)  perplexity ([\d.]+)  (\d+) tokens", output)
  return reports, torch.load(checkpoint, weights_only=True, map_location="cpu")


def compare_training(settings):
  no_eval = {**settings, "GOO_EVAL_CORPUS": "", "GOO_EVAL_EVERY": "0"}
  skipped, control = train_run(no_eval)
  assert not skipped
  reports, evaluated = train_run(settings)
  assert [int(r[0]) for r in reports] == [3, 6, 7]
  assert all(int(r[3]) == len(normalized.encode()) - 1 for r in reports)
  for key in ["model", "optimizer", "cpu_rng", "probe", "labels", "cursor"]:
    torch.testing.assert_close(evaluated[key], control[key], rtol=0, atol=0)
  model = (byte_lm.create_kernel_model("cpu", train_ops) if settings.get("GOO_MODEL") == "kernel"
    else byte_lm.create_model("cpu"))
  model.load_state_dict(control["model"])
  expected = reference(model, normalized.encode())
  assert math.isclose(float(reports[-1][1]), expected, abs_tol=3e-6)
  assert math.isclose(float(reports[-1][2]), math.exp(expected), rel_tol=3e-6)
  # A final multiple reports once. Continue with the global schedule.
  first, _ = train_run({**settings, "GOO_STEPS": "3"}, use_native=bool(settings))
  last, resumed = train_run({**settings, "GOO_STEPS": "4", "GOO_RESUME": str(checkpoint)},
    use_native=not settings)
  assert first + last == reports
  for key in ["model", "optimizer", "cpu_rng", "probe", "labels", "cursor"]:
    torch.testing.assert_close(resumed[key], control[key], rtol=0, atol=0)
  print("validation left training unchanged across restart", settings, flush=True)


compare_training({})
compare_training({"GOO_SAMPLER": "random", "GOO_PRECISION": "bf16"})
if native:
  compare_training({"GOO_MODEL": "kernel", "GOO_OPTIMIZER": "clipped_sgd", "GOO_SAMPLER": "stream"})
for changes, reason in [
  ({"GOO_EVAL_CORPUS": ""}, "GOO_EVAL_EVERY"),
  ({"GOO_EVAL_FORMAT": "xml"}, "GOO_EVAL_FORMAT"),
  ({"GOO_EVAL_TEXT_FIELD": ""}, "GOO_EVAL_TEXT_FIELD"),
  ({"GOO_EVAL_EVERY": "-1"}, "GOO_EVAL_EVERY"),
  ({"GOO_EVAL_EVERY": "2147483648"}, "GOO_EVAL_EVERY"),
  ({"GOO_EVAL_CORPUS": str(train)}, "distinct files"),
  ({"GOO_EVAL_CORPUS": str(checkpoint)}, "distinct files"),
  ({"GOO_RESUME": str(valid)}, "distinct files"),
  ({"GOO_CHECKPOINT": str(valid)}, "distinct files"),
]:
  before = checkpoint.read_bytes()
  with patch.dict(os.environ, {**options, **changes}), redirect_stdout(StringIO()) as output:
    try:
      byte_lm.main()
    except AssertionError:
      assert reason in output.getvalue(), output.getvalue()
    else:
      raise AssertionError(changes)
  assert checkpoint.read_bytes() == before
print("incompatible validation paths and settings rejected", flush=True)
