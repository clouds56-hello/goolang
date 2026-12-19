"""Reference batches, restarts and file boundaries for sharded CPU training."""

from contextlib import redirect_stdout
from io import StringIO
import json
import math
import os
from pathlib import Path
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
folder = root / "shards"
folder.mkdir(exist_ok=True)
manifest = folder / "train.json"
first = folder / "第一.txt"
second = folder / "data.jsonl"
third = folder / "last.txt"
state = root / "sharded.pt"
one = "Goo\r\n" * 12 + "!"
two = ["🦉", "the moon shines\r\n" * 7]
three = "a" * 17
first.write_bytes(one.encode())
second.write_text("".join(json.dumps({"body": s, "pad": "y" * 70000}, ensure_ascii=False) + "\n"
  for s in two), encoding="utf-8")
third.write_text(three, encoding="utf-8")
parts = [
  {"path": first.name}, {"path": second.name, "format": "jsonl", "field": "body"},
  {"path": third.name, "format": "text"},
]
manifest.write_text(json.dumps(parts), encoding="utf-8")
inputs = [one.replace("\r\n", "\n"), "".join(s.replace("\r\n", "\n") + "\n" for s in two), three]
options = {
  "GOO_DEVICE": "cpu",
  "GOO_SAMPLER": "shuffle",
  "GOO_SHUFFLE_BATCHES": "3",
  "GOO_SEED": "42",
  "GOO_CHUNK_CHARS": "3",
  "GOO_CORPUS": str(manifest),
  "GOO_CORPUS_FORMAT": "shards",
  "GOO_MODEL": "default",
  "GOO_OPTIMIZER": "adamw",
  "GOO_PRECISION": "fp32",
  "GOO_CUDA_GRAPH": "0",
  "GOO_TIMING": "0",
  "GOO_STEPS": "1",
  "GOO_CHECKPOINT": "",
  "GOO_SAVE_STATE": str(state),
  "GOO_SAVE_EVERY": "0",
  "GOO_RESUME": "",
  "GOO_EVAL_CORPUS": "",
  "GOO_EVAL_EVERY": "0",
}


def batches(texts, shuffle):
  # Independent key stream. Neither group offsets nor keys reset on a
  # file change. The byte windows themselves never span files.
  mask = (1 << 64) - 1

  def key(i):
    x = (42 + (i + 1) * 0x9e3779b97f4a7c15) & mask
    x = ((x ^ (x >> 30)) * 0xbf58476d1ce4e5b9) & mask
    x = ((x ^ (x >> 27)) * 0x94d049bb133111eb) & mask
    return x ^ (x >> 31)

  start = 0
  while True:
    for shard, text in enumerate(texts):
      values = list(text.encode())
      rows = torch.tensor([values[i:i + 17] for i in range(len(values) - 16)])
      for group in rows.split(48):
        if shuffle:
          order = sorted(range(len(group)), key=lambda i: key(start + i))
          group = group[order]
        for batch in group.split(16):
          yield shard, batch
        start += len(group)


def run(settings, use_native=False):
  env = {**options, **settings}
  if use_native and native:
    result = subprocess.run([native], env={**os.environ, **env}, text=True, capture_output=True)
    assert result.returncode == 0, result.stdout + result.stderr
    return None
  xs, ys = [], []
  embed = nn.Embedding.forward
  loss = functional.cross_entropy

  def capture_x(layer, x):
    if layer.num_embeddings == 256 and torch.is_grad_enabled():
      xs.append(x.clone())
    return embed(layer, x)

  def capture_y(scores, labels, **kwargs):
    if torch.is_grad_enabled():
      ys.append(labels.clone())
    return loss(scores, labels, **kwargs)

  with patch.dict(os.environ, env), redirect_stdout(StringIO()):
    with patch.object(nn.Embedding, "forward", capture_x), patch.object(functional, "cross_entropy", capture_y):
      byte_lm.main()
  return list(zip(xs, ys, strict=True))


def load():
  return torch.load(state, map_location="cpu", weights_only=True)


def verify(seen, expected):
  assert len(seen) == len(expected)
  for (x, y), (_, rows) in zip(seen, expected):
    assert torch.equal(x, rows[:, :-1]) and torch.equal(y, rows[:, 1:])


def train(sampler):
  stream = batches(inputs, sampler == "shuffle")
  expected = [next(stream) for _ in range(24)]
  torch.manual_seed(42)
  model = byte_lm.create_model("cpu")
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
  for _, rows in expected:
    byte_lm.train_step(model, optimizer, rows[:, :-1], rows[:, 1:])
  cfg = {"GOO_SAMPLER": sampler}
  for width in [1, 65536]:
    seen = run({**cfg, "GOO_CHUNK_CHARS": str(width), "GOO_STEPS": str(len(expected))})
    verify(seen, expected)
    control = load()
    torch.testing.assert_close(control["model"], model.state_dict(), rtol=0, atol=0)
    torch.testing.assert_close(control["optimizer"], optimizer.state_dict(), rtol=0, atol=0)
  for n in [1, 3, 4, 10, 11, 12]:
    a = {**cfg, "GOO_STEPS": str(n), "GOO_SAVE_EVERY": "3"}
    b = {**cfg, "GOO_STEPS": str(len(expected) - n), "GOO_RESUME": str(state), "GOO_CHUNK_CHARS": "7"}
    left = run(a, use_native=(n == 4))
    saved = load()
    assert saved["cursor"]["shard"] == expected[n - 1][0]
    assert len(saved["settings"]["corpus"]["shards"]) == 3
    right = run(b, use_native=(n == 3))
    if left is not None:
      verify(left, expected[:n])
    if right is not None:
      verify(right, expected[n:])
    resumed = load()
    assert resumed["step"] == len(expected)
    for key in ["model", "optimizer", "cpu_rng", "probe", "labels"]:
      torch.testing.assert_close(resumed[key], control[key], rtol=0, atol=0)
  print(sampler, "all rows, labels, tensors and six shard restarts matched", flush=True)


def evaluate():
  model = byte_lm.create_model("cpu")
  # Compute an independent weighted average over standalone files.
  reports = [byte_lm.evaluate(model, str(folder / row["path"]), row.get("format", "text"), "body", 4)
    for row in parts]
  tokens = sum(len(text.encode()) - 1 for text in inputs)
  expected = math.fsum(r["tokens"] * r["loss"] for r in reports) / tokens
  for width in [1, 65536]:
    result = byte_lm.evaluate(model, str(manifest), "shards", "", width)
    assert result["tokens"] == tokens
    assert result["batches"] == sum(r["batches"] for r in reports)
    assert math.isclose(result["loss"], expected, abs_tol=1e-10)
    assert math.isclose(result["perplexity"], math.exp(expected), rel_tol=1e-10)
  # Validation can itself rotate shards during training. It has its
  # own reader stack and must not close the live training handle.
  held_out = folder / "validation.json"
  validation_rows = []
  for name in ["a", "b"]:
    file = folder / (name + ".txt")
    file.write_text("a separate validation sample " + name, encoding="utf-8")
    validation_rows.append({"path": file.name})
  held_out.write_text(json.dumps(validation_rows), encoding="utf-8")
  base = {"GOO_STEPS": "13"}
  run(base)
  control = load()
  settings = {
    **base, "GOO_EVAL_CORPUS": str(held_out), "GOO_EVAL_FORMAT": "shards", "GOO_EVAL_EVERY": "2",
  }
  for use_native in ([False, True] if native else [False]):
    run(settings, use_native)
    evaluated = load()
    for key in ["model", "optimizer", "cpu_rng", "probe", "labels", "cursor"]:
      torch.testing.assert_close(evaluated[key], control[key], rtol=0, atol=0)
  print("shard weighted validation matched", tokens, "tokens and preserved training", flush=True)


train("stream")
train("shuffle")
evaluate()


def tracked(fn, expected):
  original_open = open
  handles = []
  paths = []

  def track(path, *args, **kwargs):
    if isinstance(path, str) and Path(path).parent == folder and path.endswith(".txt"):
      assert all(file.closed for file in handles), paths
      file = original_open(path, *args, **kwargs)
      handles.append(file)
      paths.append(Path(path))
      return file
    return original_open(path, *args, **kwargs)

  with patch("builtins.open", track):
    try:
      fn()
    finally:
      assert paths == expected, paths
      assert all(file.closed for file in handles)


def rejects(settings, needle):
  before = state.read_bytes()
  with patch.dict(os.environ, {**options, **settings}), redirect_stdout(StringIO()) as output:
    try:
      byte_lm.main()
    except AssertionError:
      assert needle in output.getvalue(), (needle, output.getvalue())
    else:
      raise AssertionError(settings)
  assert state.read_bytes() == before


def errors():
  tracked(lambda: run({"GOO_STEPS": "12"}), [first, third, first])
  # After four updates the cursor is inside a JSON shard. A resumed
  # run must not even open the earlier text file.
  run({"GOO_STEPS": "4"})
  restart = {"GOO_RESUME": str(state)}
  tracked(lambda: run(restart), [])
  assert load()["step"] == 5
  broken = root / "corrupt.pt"
  invalid = load()
  invalid["cursor"]["shard"] = 3
  torch.save(invalid, broken)
  rejects({"GOO_RESUME": str(broken)}, "shard index")
  rejects({"GOO_SAMPLER": "random"}, "GOO_SAMPLER")
  rejects({"GOO_CORPUS": ""}, "GOO_CORPUS")
  rejects({"GOO_EVAL_CORPUS": str(first)}, "distinct files")
  rejects({"GOO_SAVE_STATE": str(second)}, "distinct files")
  rejects({"GOO_CHECKPOINT": str(third)}, "distinct files")
  rejects({"GOO_RESUME": str(first)}, "distinct files")
  alias = folder / "alias.txt"
  alias.hardlink_to(first)
  other = folder / "other.json"
  try:
    other.write_text(json.dumps([{"path": alias.name}]), encoding="utf-8")
    rejects({"GOO_EVAL_CORPUS": str(other), "GOO_EVAL_FORMAT": "shards"}, "distinct files")
    rejects({"GOO_CHECKPOINT": str(alias)}, "distinct files")
  finally:
    alias.unlink()
  for spec, reason in [
    ([], "at least one shard"), ([{"path": "missing.txt"}], "shard 1"),
    ([{"path": other.name}], "own manifest"), ([{"path": "."}], "expected a file"),
    ([{}, {}], "shard 1"), ([parts[0], {"path": 1}], "shard 2"),
  ]:
    other.write_text(json.dumps(spec), encoding="utf-8")
    rejects({"GOO_CORPUS": str(other)}, reason)
  # Changing even an inactive shard or the manifest invalidates a restart.
  third.write_text(three + "!", encoding="utf-8")
  rejects(restart, "settings or corpus")
  run({})
  manifest.write_text(json.dumps(parts[::-1]), encoding="utf-8")
  rejects(restart, "settings or corpus")
  manifest.write_text(json.dumps(parts), encoding="utf-8")
  third.write_text("short", encoding="utf-8")
  tracked(lambda: rejects({"GOO_STEPS": "12"}, "shard 3"), [first, third])
  third.write_text(three, encoding="utf-8")
  model = byte_lm.create_model("cpu")
  tracked(lambda: byte_lm.evaluate(model, str(manifest), "shards", "", 3), [first, third])
  fault = OSError("update failed")
  with patch.object(torch.optim.AdamW, "step", side_effect=fault):
    try:
      tracked(lambda: run({}), [first])
    except OSError as caught:
      assert caught is fault
    else:
      raise AssertionError("training error lost")
  second.write_text('{"body":"ok"}\n{"body":null}\n', encoding="utf-8")
  tracked(lambda: rejects({"GOO_STEPS": "4"}, "line 2"), [first])
  print("reader lifetime, aliases, invalid input, cleanup and direct seek verified", flush=True)


errors()
