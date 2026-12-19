"""Verify a captured training loop against fresh eager samples and updates."""

from contextlib import redirect_stdout
from io import StringIO
import math
import os
from pathlib import Path
import re
import subprocess
import sys
from unittest.mock import patch

import torch


root = Path(sys.argv[1]).resolve()
native = Path(sys.argv[2]).resolve()
sys.path.insert(0, str(root))
import byte_lm as api
import train_ops

corpus = "Three little birds sang together. 三只鸟\n" * 4
(root / "corpus.txt").write_text(corpus, encoding="utf-8")
torch.set_num_threads(1)


def check_failed_warmup():
  env = {
    "GOO_DEVICE": "cuda",
    "GOO_CUDA_GRAPH": "1",
    "GOO_STEPS": "4",
    "GOO_SEED": "42",
    "GOO_SAMPLER": "random",
    "GOO_CORPUS_FORMAT": "text",
    "GOO_MODEL": "default",
    "GOO_OPTIMIZER": "adamw",
    "GOO_CORPUS": str(root / "corpus.txt"),
    "GOO_CHECKPOINT": "",
    "GOO_RESUME": "",
    "GOO_SAVE_STATE": "",
    "GOO_SAVE_EVERY": "0",
    "GOO_VOCAB_SIZE": "256",
    "GOO_LOSS_LAYOUT": "sequence",
    "GOO_EVAL_CORPUS": "",
    "GOO_EVAL_EVERY": "0",
  }
  parent = torch.cuda.current_stream()
  waits = []
  wait_stream = torch.cuda.Stream.wait_stream
  failure = RuntimeError("stop during warmup")
  side = None

  def wait(stream, other):
    waits.append((stream, other, torch.cuda.current_stream()))
    wait_stream(stream, other)

  def fail(*args, **kwargs):
    nonlocal side
    side = torch.cuda.current_stream()
    assert side != parent and (side, parent, parent) in waits
    waits.clear()
    raise failure

  with patch.dict(os.environ, env), patch.object(torch.cuda.Stream, "wait_stream", wait):
    with patch.object(torch.optim.AdamW, "zero_grad", fail):
      try:
        api.main()
      except RuntimeError as error:
        assert error is failure
      else:
        raise AssertionError("warmup failure was swallowed")
  assert torch.cuda.current_stream() == parent
  assert waits.count((parent, side, parent)) == 1, waits


def eager(variant, method, steps, bf16, layout, limit):
  torch.manual_seed(42)
  rows = torch.tensor(list(corpus.encode()), device="cuda").unfold(0, 17, 1)
  if variant == "kernel":
    model = api.create_kernel_model("cuda", train_ops)
  else:
    model = api.create_model("cuda")
  api.set_loss_layout(model, layout)
  api.set_micro_batch_size(model, limit)
  if method == "adamw":
    optimizer = torch.optim.AdamW(model.parameters(), lr=0.003, capturable=True)

  def batch():
    selected = rows.index_select(0, torch.randint(len(rows), (16,), device="cuda"))
    return selected[:, :-1], selected[:, 1:]

  probe, labels = batch()

  def score():
    with torch.no_grad():
      pieces = zip(probe.split(limit), labels.split(limit), strict=True)
      return sum(api.loss_for(model, a, b).item() * len(a) for a, b in pieces) / len(probe)

  before = score()
  reports = {}
  for step in range(1, steps + 1):
    x, y = batch()
    if method == "adamw":
      loss = api.train_adamw(model, optimizer, x, y, bf16)
    else:
      loss = api.train_clipped_fused(model, train_ops, x, y, 0.1, bf16)
    if step % 16 == 0:
      reports[step] = loss.item()
  after = score()
  return model.state_dict(), torch.cuda.get_rng_state(), reports, before, after


def compare(variant, method, steps, layout="sequence", limit=16):
  precision = os.getenv("GOO_PRECISION", "fp32")
  weights, rng, reports, before, after = eager(variant, method, steps, precision == "bf16", layout, limit)
  checkpoint = root / "bytecode.pt"
  env = {
    "GOO_DEVICE": "cuda:0" if steps == 17 else "cuda",
    "GOO_CUDA_GRAPH": "1",
    "GOO_MODEL": variant,
    "GOO_OPTIMIZER": method,
    "GOO_PRECISION": precision,
    "GOO_STEPS": str(steps),
    "GOO_SEED": "42",
    "GOO_SAMPLER": "random",
    "GOO_CORPUS_FORMAT": "text",
    "GOO_TIMING": "1",
    "GOO_CORPUS": str(root / "corpus.txt"),
    "GOO_CHECKPOINT": str(checkpoint),
    "GOO_RESUME": "",
    "GOO_SAVE_STATE": "",
    "GOO_SAVE_EVERY": "0",
    "GOO_VOCAB_SIZE": "256",
    "GOO_LOSS_LAYOUT": layout,
    "GOO_MICRO_BATCH_SIZE": str(limit),
    "GOO_EVAL_CORPUS": "",
    "GOO_EVAL_EVERY": "0",
    "PYTHONPATH": str(root),
    "PYTHONWARNINGS": "error::UserWarning",
  }

  def verify(path, report):
    saved = torch.load(path, map_location="cuda", weights_only=True)
    torch.testing.assert_close(saved, weights, atol=0, rtol=0)
    # The report rounds losses to four decimal places.
    updates = re.findall(r"step (\d+)  training loss ([\d.]+)", report)
    assert [int(n) for n, _ in updates] == list(reports), report
    for step, loss in updates:
      assert math.isclose(float(loss), reports[int(step)], abs_tol=0.0001), report
    timing = re.search(r"training ([\d.]+) s  (\d+) tokens/s", report)
    assert timing and float(timing[1]) > 0 and int(timing[2]) > 0, report
    # The display rounds time to microseconds and throughput to whole
    # tokens per second. Both rounding intervals constrain the product.
    seconds, rate = float(timing[1]), int(timing[2])
    low = (seconds - 0.0000005) * (rate - 0.5)
    high = (seconds + 0.0000005) * (rate + 0.5)
    assert low <= steps * 256 <= high, report
    assert env["GOO_DEVICE"] + "  fixed batch loss" in report, report
    probe = re.search(r"fixed batch loss ([\d.]+) -> ([\d.]+)", report)
    assert probe and math.isclose(float(probe[1]), before, abs_tol=0.0001), report
    assert math.isclose(float(probe[2]), after, abs_tol=0.0001), report

  stream = torch.cuda.current_stream()
  output = StringIO()
  calls = 0
  original = torch.cuda.CUDAGraph.replay

  def replay(graph):
    nonlocal calls
    calls += 1
    return original(graph)

  with patch.dict(os.environ, env), patch.object(torch.cuda.CUDAGraph, "replay", replay):
    with redirect_stdout(output):
      api.main()
  assert calls == max(0, steps - 3), calls
  assert torch.cuda.current_stream() == stream and torch.is_grad_enabled()
  assert not torch.is_autocast_enabled("cuda")
  assert torch.equal(torch.cuda.get_rng_state(), rng)
  verify(checkpoint, output.getvalue())

  checkpoint = root / "native.pt"
  env["GOO_CHECKPOINT"] = str(checkpoint)
  result = subprocess.run([native], env={**os.environ, **env}, check=True, text=True, stdout=subprocess.PIPE)
  verify(checkpoint, result.stdout)
  if steps >= 16:
    # Each side warms up, captures and replays a new graph. Carry the
    # device generator across the restart along with optimizer state.
    saved = root / "restart.pt"
    half = steps // 2
    start = {
      **env, "GOO_STEPS": str(half), "GOO_CHECKPOINT": "",
      "GOO_SAVE_STATE": str(saved), "GOO_SAVE_EVERY": "2",
    }
    with patch.dict(os.environ, start), redirect_stdout(StringIO()):
      api.main()
    assert torch.load(saved, weights_only=True, map_location="cpu")["step"] == half
    finish = {
      **os.environ, **env, "GOO_STEPS": str(steps - half),
      "GOO_RESUME": str(saved), "GOO_SAVE_STATE": str(saved),
    }
    subprocess.run([native], env=finish, check=True, text=True, stdout=subprocess.PIPE)
    restored = torch.load(saved, weights_only=True, map_location="cpu")
    assert restored["step"] == steps
    assert torch.equal(restored["cuda_rng"], rng)
    torch.testing.assert_close(restored["model"], {k: v.cpu() for k, v in weights.items()}, atol=0, rtol=0)
  print(variant, method, precision, layout, limit, "rows per forward,", steps, "steps,", calls,
    "replays, eager weights, losses and sampler matched")


check_failed_warmup()
for case in [
  ("kernel", "adamw", 1),
  ("default", "adamw", 3),
  ("default", "clipped_sgd", 4),
  ("default", "adamw", 16),
  ("kernel", "clipped_sgd", 17),
  ("kernel", "adamw", 33),
  ("default", "adamw", 17, "flat"),
  ("kernel", "clipped_sgd", 17, "flat"),
  ("default", "adamw", 17, "flat", 5),
  ("kernel", "clipped_sgd", 17, "sequence", 5),
]:
  compare(*case)
