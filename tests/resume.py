"""Compare interrupted and uninterrupted training on real CPU PyTorch."""

from contextlib import redirect_stdout
from io import StringIO
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from unittest.mock import patch

import torch
from torch import nn
import torch.nn.functional as functional


root = Path(sys.argv[1]).resolve().parent
native = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
sys.path.insert(0, str(root))
import byte_lm

torch.set_num_threads(1)
corpus = root / "corpus.txt"
state = root / "training.pt"
weights = root / "weights.pt"
baseline = root / "baseline.pt"
settings = {
  "GOO_DEVICE": "cpu",
  "GOO_MODEL": "default",
  "GOO_OPTIMIZER": "adamw",
  "GOO_PRECISION": "fp32",
  "GOO_CUDA_GRAPH": "0",
  "GOO_SAMPLER": "shuffle",
  "GOO_SEED": "42",
  "GOO_SHUFFLE_BATCHES": "3",
  "GOO_CORPUS_FORMAT": "text",
  "GOO_TEXT_FIELD": "text",
  "GOO_CORPUS": str(corpus),
  "GOO_TIMING": "0",
  "GOO_STEPS": "1",
  "GOO_CHUNK_CHARS": "3",
  "GOO_CHECKPOINT": "",
  "GOO_SAVE_STATE": str(state),
  "GOO_RESUME": "",
  "GOO_SAVE_EVERY": "0",
  "GOO_VOCAB_SIZE": "256",
  "GOO_LOSS_LAYOUT": "sequence",
  "GOO_EVAL_CORPUS": "",
  "GOO_EVAL_EVERY": "0",
}
resume = {"GOO_RESUME": str(state)}


def load(path=state):
  return torch.load(path, weights_only=True, map_location="cpu")


def run(options, use_native=False):
  env = {**settings, **options}
  if use_native and native:
    result = subprocess.run([native], env={**os.environ, **env, "PYTHONPATH": str(root)},
      text=True, capture_output=True)
    assert result.returncode == 0, result.stdout + result.stderr
    return result.stdout, None
  inputs, labels = [], []
  embed = nn.Embedding.forward
  loss = functional.cross_entropy

  def record_input(layer, x):
    if layer.num_embeddings == 256:
      inputs.append(x.tolist())
    return embed(layer, x)

  def record_labels(scores, y):
    labels.append(y.reshape(-1, 16).tolist())
    return loss(scores, y)

  output = StringIO()
  with patch.dict(os.environ, env), redirect_stdout(output):
    with patch.object(nn.Embedding, "forward", record_input):
      with patch.object(functional, "cross_entropy", record_labels):
        byte_lm.main()
  assert len(labels) == len(inputs) == int(env["GOO_STEPS"]) + 2
  return output.getvalue(), list(zip(inputs, labels))


def identical(a, b):
  if isinstance(a, torch.Tensor):
    torch.testing.assert_close(a, b, atol=0, rtol=0)
  elif isinstance(a, dict):
    assert a.keys() == b.keys()
    for key in a:
      identical(a[key], b[key])
  elif isinstance(a, (list, tuple)):
    for x, y in zip(a, b, strict=True):
      identical(x, y)
  else:
    assert a == b, (a, b)


def compare(text, steps, split, *, first=1, second=11, hosts=None, **options):
  corpus.write_bytes(text.encode())
  full = {**options, "GOO_STEPS": str(steps), "GOO_CHUNK_CHARS": str(first)}
  _, expected = run({**full, "GOO_SAVE_STATE": str(baseline)})
  a = {**full, "GOO_STEPS": str(split), "GOO_SAVE_EVERY": "2"}
  b = {**full, **resume, "GOO_STEPS": str(steps - split),
    "GOO_CHUNK_CHARS": str(second), "GOO_CHECKPOINT": str(weights)}
  report, left = run(a)
  saves = [*range(2, split, 2), split]
  assert [int(x) for x in re.findall("saved training state at step (\\d+)", report)] == saves
  checkpoint = load()
  assert checkpoint["step"] == split
  assert checkpoint["settings"].get("loss_layout", "sequence") == options.get("GOO_LOSS_LAYOUT", "sequence")
  if options.get("GOO_SAMPLER") == "random":
    assert checkpoint["cursor"] == {}
  assert (checkpoint["probe"].tolist(), checkpoint["labels"].tolist()) == expected[0]
  report, right = run(b)
  assert f"resuming training from step {split}\n" in report
  assert f"saved training state at step {steps}\n" in report
  if split < 16 <= steps:
    assert "step 16  training loss" in report
  assert left[0] == left[-1] == right[0] == right[-1] == expected[0]
  assert left[1:-1] + right[1:-1] == expected[1:-1]
  saved = load()
  control = load(baseline)
  assert control["step"] == saved["step"] == steps
  assert bool(saved["optimizer"]) == (options.get("GOO_OPTIMIZER", "adamw") == "adamw")
  # Changed read sizes can change lookahead without changing the next row.
  for key in control.keys() - {"cursor"}:
    identical(control[key], saved[key])
  identical(load(weights), control["model"])
  # A further restart checks that the new cursor also advances correctly.
  run({**options, **resume})
  actual = load()
  run({**options, "GOO_RESUME": str(baseline)})
  reference = load()
  for key in ["model", "optimizer", "cpu_rng", "probe", "labels"]:
    identical(actual[key], reference[key])
  if native and hosts:
    run(a, use_native=hosts == "first")
    run(b, use_native=hosts == "last")
    identical(load(), saved)
    identical(load(weights), control["model"])
  print("resume matched", steps, split, first, second, hosts, options, flush=True)


# Short final groups, an exact group, passes, multibyte text and CRLF.
text = "Goo 训练!\r\n" * 5
compare(text, 17, 5, first=2, second=65536, hosts="last", GOO_SAMPLER="random")
compare(text, 13, 4, first=65536, second=1, hosts="first", GOO_SAMPLER="stream")
compare(text, 7, 1, first=65536, second=2, hosts="last")
compare("x" * 64, 6, 3, GOO_SHUFFLE_BATCHES="3")
compare(text, 9, 2, hosts="first", GOO_LOSS_LAYOUT="flat")
compare("y" * 17, 5, 2, GOO_SAMPLER="stream")
compare(text, 9, 4, first=1, second=7, GOO_SEED="9223372036854775807", GOO_PRECISION="bf16")
doc = json.dumps({"body": "训练 alpha\r\n" * 11}, ensure_ascii=False)
records = (doc + "\r\n") * 4
jsonl = {"GOO_CORPUS_FORMAT": "jsonl", "GOO_TEXT_FIELD": "body"}
compare(records, 19, 1, first=3, second=65536, hosts="first", **jsonl)
compare(records, 6, 2, first=65536, second=7, GOO_SAMPLER="stream", **jsonl)
# CR exactly at the last byte of a 64 KiB line-reader block.
wide = doc + " " * (65535 - len(doc.encode())) + "\r\n" + records
compare(wide, 19, 3, first=13, second=2, GOO_SAMPLER="stream", **jsonl)
if (root / "train_ops.so").exists():
  compare(text, 7, 2, hosts="last", GOO_MODEL="kernel", GOO_PRECISION="bf16")
  compare(text, 8, 2, hosts="last", GOO_MODEL="kernel", GOO_PRECISION="bf16",
    GOO_OPTIMIZER="clipped_sgd", GOO_LOSS_LAYOUT="flat")
  compare(text, 8, 3, hosts="first", GOO_OPTIMIZER="clipped_sgd", GOO_SAMPLER="random")
  compare(records, 9, 2, first=3, second=9, hosts="last", GOO_OPTIMIZER="clipped_sgd",
    GOO_MODEL="kernel", GOO_PRECISION="bf16", **jsonl)


def rejects(options, needle, errors=(AssertionError,)):
  before = state.read_bytes()
  output = StringIO()
  with patch.dict(os.environ, {**settings, **options}), redirect_stdout(output):
    try:
      byte_lm.main()
    except errors as error:
      assert needle in output.getvalue() + str(error), (needle, output.getvalue(), error)
    else:
      raise AssertionError(options)
  assert state.read_bytes() == before


def failure_checks():
  corpus.write_text(text, encoding="utf-8")
  run({"GOO_CHECKPOINT": str(weights)})
  if os.name == "posix":
    assert state.stat().st_mode & 0o777 == 0o600
    assert weights.stat().st_mode & 0o777 == 0o600
  saved = load()
  assert saved["cursor"]["pending"]["offset"] == 16
  for key, value in [
    ("GOO_SEED", "9"), ("GOO_SAMPLER", "stream"), ("GOO_PRECISION", "bf16"),
    ("GOO_SHUFFLE_BATCHES", "1"), ("GOO_CORPUS_FORMAT", "jsonl"), ("GOO_LOSS_LAYOUT", "flat"),
  ]:
    rejects({**resume, key: value}, "settings or corpus")
  rejects({"GOO_RESUME": str(weights)}, "version")
  rejects({"GOO_SAVE_EVERY": "1", "GOO_SAVE_STATE": ""}, "requires GOO_SAVE_STATE")
  for value in ["-1", "2147483648", "1.5", ""]:
    rejects({"GOO_SAVE_EVERY": value}, "GOO_SAVE_EVERY")
  for options in [
    {"GOO_CHECKPOINT": str(state)},
    {"GOO_CHECKPOINT": str(corpus)},
    {"GOO_SAVE_STATE": str(corpus)},
    {**resume, "GOO_CHECKPOINT": str(state), "GOO_SAVE_STATE": ""},
  ]:
    rejects(options, "distinct files")
  for alias in ["hard", "symbolic"]:
    path = root / (alias + ".pt")
    if alias == "hard":
      path.hardlink_to(state)
    else:
      path.symlink_to(state)
    try:
      rejects({"GOO_CHECKPOINT": str(path)}, "distinct files")
    finally:
      path.unlink()
  assert corpus.read_bytes() == text.encode()
  unreadable = root / "invalid.pt"
  for path, bad, reason in [
    (["version"], 99, "version"), (["step"], -1, "step"),
    (["settings", "model"], "other", "settings or corpus"),
    (["settings", "optimizer"], "other", "settings or corpus"),
    (["settings", "device"], "other", "settings or corpus"),
    (["settings", "graph"], True, "settings or corpus"),
    (["probe"], saved["probe"].float(), "probe"),
    (["labels"], saved["labels"][:, :-1], "probe"),
    (["cursor"], {}, "sampler"),
    (["cursor", "started"], False, "stream progress"),
    (["cursor", "queued"], torch.ones(1), "byte buffer"),
    (["cursor", "shuffle"], -2, "shuffle generator"),
    (["cursor", "pending", "offset"], 0, "shuffle offset"),
    (["cursor", "pending", "rows"], torch.ones(3), "shuffle rows"),
    (["cursor", "pending", "indices"], torch.zeros(48, dtype=torch.long), "shuffle permutation"),
  ]:
    data = load()
    parent = data
    for key in path[:-1]:
      parent = parent[key]
    parent[path[-1]] = bad
    torch.save(data, unreadable)
    rejects({"GOO_RESUME": str(unreadable)}, reason)
  # Resuming without a save target leaves the original file alone.
  before = state.read_bytes()
  run({**resume, "GOO_SAVE_STATE": ""})
  assert state.read_bytes() == before
  # A failing writer may have already written part of its own file.
  def broken_save(data, path):
    assert Path(path).parent.parent == root
    Path(path).write_bytes(b"partial")
    raise OSError("simulated disk error")

  files = set(root.iterdir())
  before_weights = weights.read_bytes()
  with patch.object(torch, "save", broken_save):
    rejects(resume, "simulated disk error", (OSError,))
    rejects({"GOO_CHECKPOINT": str(weights), "GOO_SAVE_STATE": ""}, "simulated disk error", (OSError,))
  assert set(root.iterdir()) == files
  assert weights.read_bytes() == before_weights
  # A valid global step is wider than a single invocation's i32 count.
  torch.save({**saved, "step": 2**31 - 1}, unreadable)
  report, _ = run({"GOO_RESUME": str(unreadable), "GOO_SAVE_STATE": ""})
  assert "step 2147483648  training loss" in report
  corpus.write_text(text + "!", encoding="utf-8")
  rejects(resume, "settings or corpus")
  corpus.write_text(records, encoding="utf-8")
  run(jsonl)
  rejects({**resume, **jsonl, "GOO_TEXT_FIELD": "missing"}, "settings or corpus")
  print("incompatible paths, settings, cursors and failed saves preserved prior files", flush=True)


def interrupted():
  corpus.write_bytes(("resume this stream 训练\r\n" * 1000).encode())
  # A genuine failed update should leave the last successful periodic save.
  calls = 0
  original = torch.optim.AdamW.step

  def fail_at_five(optimizer, *args, **kwargs):
    nonlocal calls
    calls += 1
    if calls == 5:
      raise InterruptedError("interrupted")
    return original(optimizer, *args, **kwargs)

  options = {"GOO_STEPS": "9", "GOO_SAMPLER": "stream", "GOO_CHUNK_CHARS": "2"}
  run({**options, "GOO_SAVE_STATE": str(baseline)})
  with patch.object(torch.optim.AdamW, "step", fail_at_five):
    try:
      run({**options, "GOO_SAVE_EVERY": "2"})
    except InterruptedError:
      pass
    else:
      raise AssertionError("expected interruption")
  saved = load()
  assert calls == 5 and saved["step"] == 4
  position = saved["cursor"]["reader"]["position"]
  assert position > 0
  reads = []
  original_open = open

  def tracked(path, *args, **kwargs):
    file = original_open(path, *args, **kwargs)
    if path == str(corpus):
      read = file.read

      def record(size):
        reads.append(file.tell())
        return read(size)

      file.read = record
    return file

  with patch("builtins.open", tracked):
    run({**options, **resume, "GOO_STEPS": "5", "GOO_SAVE_EVERY": "2"})
  assert reads[0] == position
  identical(load(), load(baseline))
  print("failure at update 5 resumed from update 4 without reading the prefix", flush=True)


failure_checks()
interrupted()
