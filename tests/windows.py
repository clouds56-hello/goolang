"""Variable training windows against independent samplers and PyTorch predictions."""

from contextlib import redirect_stdout
from io import StringIO
import json
import math
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
from unittest.mock import patch

import torch
import torch.nn.functional as functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import load
from training_batches import observe, shard_batches, verify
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
state = root / "windows.pt"
manifest = root / "windows.json"
text = root / "words.txt"
records = root / "entries.jsonl"
short = root / "short.bin"
wide = root / "wide.bin"
text.write_bytes(("Goo海\r\n" * 5 + "!").encode())
words = ["🦉\r\na", "ABCD", "sea\rwater"]
records.write_text("".join(json.dumps({"body": x}) + "\n" for x in words), encoding="utf-8")
ids = [
  list(text.read_text(encoding="utf-8").encode()),
  list("🦉\na\nABCD\nsea\nwater\n".encode()),
  [(23 * i + 17) % 512 for i in range(31)],
  [(31 * i + 27) % 512 for i in range(19)],
]
short.write_bytes(struct.pack("<31H", *ids[2]))
wide.write_bytes(struct.pack("<19I", *ids[3]))
manifest.write_text(json.dumps([
  {"path": text.name}, {"path": records.name, "format": "jsonl", "field": "body"},
  {"path": short.name, "format": "u16le"}, {"path": wide.name, "format": "u32le"},
]), encoding="utf-8")


def rejects(call, reason=""):
  with redirect_stdout(StringIO()) as out:
    try:
      call()
    except (AssertionError, RuntimeError, OverflowError, TypeError):
      assert reason in out.getvalue(), out.getvalue()
      return
  raise AssertionError("invalid input accepted " + reason)


def check_windows(api):
  for source, fmt, values in [(text.read_text(encoding="utf-8").encode(), "u8", ids[0]),
    (short.read_bytes(), "u16le", ids[2]), (wide.read_bytes(), "u32le", ids[3])]:
    for length in [1, 3, 16, len(values) - 1]:
      rows = api.token_windows(source, fmt, 512, length, "cpu")
      expected = [values[i:i + length + 1] for i in range(len(values) - length)]
      exact(rows, torch.tensor(expected))
      assert rows.stride() == (1, 1) and rows.untyped_storage().nbytes() == 8 * len(values)
    rejects(lambda: api.token_windows(source, fmt, 512, len(values), "cpu"))
  for length in [0, -1, 8193, True, 1.0, 2**40, 2**32 + 1]:
    rejects(lambda: api.create_transformer("cpu", {"context": length}))
    rejects(lambda: api.token_windows(b"abc", "u8", 256, length, "cpu"))
  rejects(lambda: api.token_windows(b"abc", "u8", 99, 2, "cpu"))
  rejects(lambda: api.token_windows(b"abc", "text", 256, 2, "cpu"))
  rejects(lambda: api.token_windows(b"abc", "u8", 2**32 + 256, 2, "cpu"))
  rejects(lambda: api.token_windows(b"abcde", "u16le", 256, 1, "cpu"))
  many = api.token_windows(b"x" * 65536, "u8", 256, 8192, "cpu")
  assert many.shape == (57344, 8193) and many.untyped_storage().nbytes() == 524288
  model = api.create_transformer("cpu", {"context": 8192, "width": 4})
  assert model["positions"].weight.shape == (8192, 4)
  rejects(lambda: api.logits(model, torch.zeros(1, 8193, dtype=torch.long)))
  rejects(lambda: api.logits(model, torch.zeros(1, 0, dtype=torch.long)))
  small = api.create_model("cpu")
  for bad in [0, 4097, 2**32 + 1]:
    rejects(lambda: api.evaluate_batched(small, str(text), "text", "", 1, bad))
  rejects(lambda: api.evaluate_batched(small, str(text), "text", "", 2**32 + 1, 4))


def check_scores(api, context, kernel):
  config = dict(vocab_size=512, width=24, heads=3, layers=2, ff_width=45, context=context)
  torch.manual_seed(123)
  if kernel:
    model = api.create_kernel_transformer("cpu", ops, config)
  else:
    model = api.create_transformer("cpu", config)
  assert api.model_config(model) == config
  torch.manual_seed(123)
  control = reference(**config, kernel=kernel)
  exact(model.state_dict(), control.state_dict())
  control.eval()
  losses = []
  with torch.no_grad():
    for values in ids:
      data = torch.tensor(values)
      for end in range(1, len(values)):
        x = data[max(0, end - context):end].unsqueeze(0)
        scores = predict(control, x, ordered_rms=False)[:, -1, :].double()
        losses.append(functional.cross_entropy(scores, data[end:end + 1]).item())
  target = math.fsum(losses) / len(losses)
  for chunk, batch in [(1, 1), (5, 7), (65536, 4096), (7, 16)]:
    args = (model, str(manifest), "shards", "", chunk)
    stats = api.evaluate_batched(*args, batch)
    assert stats["tokens"] == len(losses)
    assert stats["batches"] == sum(math.ceil((len(x) - context) / batch) for x in ids)
    assert math.isclose(stats["loss"], target, abs_tol=2e-6), (stats, target)
    assert math.isclose(stats["perplexity"], math.exp(target), rel_tol=2e-6)
    if batch == 16:
      assert api.evaluate(*args) == stats
  print(api.__file__, "checked", len(losses), "held-out labels, context", context, flush=True)


for api in apis:
  check_windows(api)
  check_scores(api, 1, False)
  check_scores(api, 13, bool(ops))


base = {
  "GOO_MODEL": "default", "GOO_DEVICE": "cpu", "GOO_PRECISION": "fp32", "GOO_SEED": "42",
  "GOO_VOCAB_SIZE": "512", "GOO_LOSS_LAYOUT": "sequence", "GOO_SAMPLER": "shuffle",
  "GOO_CORPUS": str(manifest), "GOO_CORPUS_FORMAT": "shards", "GOO_CHUNK_CHARS": "65536",
  "GOO_SHUFFLE_BATCHES": "3", "GOO_STEPS": "1", "GOO_SAVE_STATE": str(state),
  "GOO_CONTEXT": "7", "GOO_BATCH_SIZE": "5", "GOO_OPTIMIZER": "adamw", "GOO_TIMING": "1",
  "GOO_SAVE_EVERY": "0", "GOO_RESUME": "", "GOO_CUDA_GRAPH": "0", "GOO_CHECKPOINT": "",
  "GOO_EVAL_EVERY": "0", "GOO_EVAL_CORPUS": "",
}


def run(options, executable=False):
  settings = {**base, **options}
  if executable and native:
    result = subprocess.run([native], env={**os.environ, **settings, "PYTHONPATH": str(root)},
      text=True, capture_output=True)
    assert result.returncode == 0, result.stdout + result.stderr
    return result.stdout, None
  out = StringIO()
  batches = observe(bytecode.main, settings, 512, output=out)
  return out.getvalue(), batches


def read():
  return torch.load(state, map_location="cpu", weights_only=True)


def train(sampler, context, size, split, *, kernel=False, bf16=False):
  steps = 20
  config = dict(GOO_SAMPLER=sampler, GOO_CONTEXT=str(context), GOO_BATCH_SIZE=str(size))
  if kernel:
    config.update(GOO_MODEL="kernel", GOO_OPTIMIZER="clipped_sgd", GOO_LOSS_LAYOUT="flat")
  if bf16:
    config["GOO_PRECISION"] = "bf16"
  torch.manual_seed(42)
  control = reference(512, 32, 4, 1, 64, kernel, context)
  optimizer = torch.optim.AdamW(control.parameters(), lr=0.003)
  if sampler == "random":
    config.update(GOO_CORPUS=str(short), GOO_CORPUS_FORMAT="u16le")
    rows = torch.tensor(ids[2]).unfold(0, context + 1, 1)
    probe = rows[torch.randint(len(rows), (size,))]
    expected = [(0, rows[torch.randint(len(rows), (size,))]) for _ in range(steps)]
  else:
    stream = shard_batches(ids, sampler == "shuffle", context=context, batch_size=size)
    expected = [next(stream) for _ in range(steps)]
    probe = expected[0][1]
    assert any(len(rows) < size for _, rows in expected)
    assert {shard for shard, _ in expected} == set(range(4))
  for _, rows in expected:
    optimizer.zero_grad(set_to_none=True)
    with torch.autocast("cpu", dtype=torch.bfloat16, enabled=bf16):
      scores = predict(control, rows[:, :-1], ordered_rms=kernel)
      if kernel:
        loss = functional.cross_entropy(scores.flatten(0, 1), rows[:, 1:].flatten())
      else:
        loss = functional.cross_entropy(scores.transpose(1, 2), rows[:, 1:])
    loss.backward()
    if kernel:
      with torch.no_grad():
        for p in control.parameters():
          p.copy_(p - p.grad.clamp(-1, 1) * 0.1)
    else:
      optimizer.step()
  out, batches = run({**config, "GOO_STEPS": str(steps), "GOO_CHUNK_CHARS": "1"})
  verify(batches, expected)
  match = re.search(r"training ([\d.]+) s  (\d+) tokens/s", out)
  assert match, out
  seconds, rate = float(match[1]), int(match[2])
  tokens = sum(len(rows) * context for _, rows in expected)
  assert (seconds - 5e-7) * (rate - 0.5) <= tokens <= (seconds + 5e-7) * (rate + 0.5)
  direct = read()
  exact(direct["probe"], probe[:, :-1])
  exact(direct["labels"], probe[:, 1:])
  torch.testing.assert_close(direct["model"], control.state_dict())
  if not kernel:
    torch.testing.assert_close(direct["optimizer"], optimizer.state_dict())
  run({**config, "GOO_STEPS": str(split)}, executable=kernel)
  assert read()["settings"]["context"] == context and read()["settings"]["batch_size"] == size
  run({**config, "GOO_RESUME": str(state), "GOO_CHUNK_CHARS": "3", "GOO_STEPS": str(steps - split)},
    executable=not kernel)
  after = read()
  for key in ["step", "settings", "probe", "labels", "model", "optimizer", "cpu_rng"]:
    exact(direct[key], after[key])
  print(sampler, context, size, "matched", steps, "updates,", tokens, "tokens and restart", flush=True)


train("random", 27, 3, 3)
train("stream", 1, 8, 5, bf16=True)
train("shuffle", 7, 5, 1, kernel=bool(ops))
train("shuffle", 13, 6, 4)


def reject_run(options, reason):
  with patch.dict(os.environ, {**base, **options}):
    rejects(bytecode.main, reason)


def check_restart():
  run({})
  resume = {"GOO_RESUME": str(state)}
  saved = read()
  cursor = saved["cursor"]
  pending = cursor["pending"]
  rows = pending["rows"]
  assert rows.shape == (15, 8) and rows.stride() == (1, 1)
  assert rows.untyped_storage().nbytes() == 8 * (15 + 7)
  assert cursor["queued"].tolist() == ids[0][15:]
  assert pending["offset"] == 5
  reject_run({**resume, "GOO_CONTEXT": "6"}, "settings")
  reject_run({**resume, "GOO_BATCH_SIZE": "3", "GOO_SHUFFLE_BATCHES": "5"}, "settings")
  # A dense representation from an older device can still be restored.
  dense = rows.contiguous()
  pending["rows"] = dense
  torch.save(saved, state)
  run(resume)
  result = read()
  pending["rows"] = rows
  torch.save(saved, state)
  run(resume)
  exact(result, read())
  dense[2, 3] += 1
  for part, key, value, reason in [
    (saved, "probe", saved["probe"][:, 1:], "probe"),
    (saved, "labels", saved["labels"].roll(1, 1), "probe shift"),
    (pending, "rows", dense, "shuffle rows"),
    (pending, "rows", rows[:, :-1], "shuffle rows"),
    (pending, "offset", 4, "shuffle offset"),
    (cursor, "queued", torch.zeros(6, dtype=torch.uint8), "stream overlap"),
    (cursor, "queued", torch.zeros(7, dtype=torch.uint8), "shuffle overlap"),
    (cursor, "queued", torch.zeros(4 * 65536 + 7, dtype=torch.uint8), "byte buffer"),
  ]:
    original = part[key]
    part[key] = value
    torch.save(saved, state)
    reject_run(resume, reason)
    part[key] = original
  for key, maximum in [("GOO_BATCH_SIZE", 4096), ("GOO_CONTEXT", 8192)]:
    for bad in ["", "0", "-1", "1.2", "x", str(maximum + 1)]:
      reject_run({key: bad}, key)
  for fmt, path, phrase in [("text", text, "UTF-8 bytes"), ("u32le", wide, "token IDs")]:
    for sampler in ["random", "stream"]:
      reject_run(dict(GOO_CONTEXT="36", GOO_CORPUS_FORMAT=fmt, GOO_CORPUS=str(path),
        GOO_SAMPLER=sampler), "at least 37 " + phrase)
  print("verified compact shuffled state, dense compatibility and invalid settings", flush=True)


check_restart()
