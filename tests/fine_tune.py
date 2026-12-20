"""Stream supervised examples and compare each CPU parameter to independent AdamW."""

from contextlib import redirect_stdout
from io import StringIO
import json
import math
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
from unittest.mock import patch

import torch
from torch.nn import functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import load
from transformer_reference import exact, predict, reference

torch.set_num_threads(1)
module = Path(sys.argv[1]).resolve()
root = module.parent
api = load("byte_lm", module)
native = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
if native:
  sys.path.insert(0, str(root))
  ops = load("train_ops", root / "train_ops.so")
  sys.modules["train_ops"] = ops
clean = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
clean.update(PYTHONPATH=str(root), GOO_DEVICE="cpu")
vocab = b"GBPE\x01a\0b\0\0\x01\0\x01"
pairs = [
  ("ab", "abab"), ("a", "bab"), ("\0🦀", "问\n"), (" ", "日"), ("e\u0301", "!\n"),
]
settings = dict(GOO_PROMPT_FIELD="q", GOO_COMPLETION_FIELD="a", GOO_EPOCHS="3",
  GOO_BATCH_SIZE="3", GOO_MICRO_BATCH_SIZE="2", GOO_LEARNING_RATE="0.002",
  GOO_WARMUP_STEPS="2", GOO_DECAY_END="6", GOO_MIN_LEARNING_RATE="0.0002",
  GOO_ACTIVATION_CHECKPOINTING="1", GOO_MAX_GRAD_NORM="0.25", GOO_LOSS_LAYOUT="flat")


def read(path):
  return torch.load(path, weights_only=True, map_location="cpu")


def run(args, options, program=None, error=None):
  env = {**clean, **options}
  command = ["fine_tune", *map(str, args)]
  if program:
    result = subprocess.run([program, *command], cwd=args[0].parent, env=env, capture_output=True, text=True)
    if error:
      assert result.returncode and error in result.stdout + result.stderr, result
    else:
      assert result.returncode == 0, result.stdout + result.stderr
    return result.stdout
  with redirect_stdout(StringIO()) as out, patch.dict(os.environ, env, clear=True):
    with patch.object(sys, "argv", [str(module), *command]):
      try:
        runpy.run_path(str(module), run_name="__main__")
      except (AssertionError, RuntimeError, ValueError):
        if not error:
          raise
        assert error in out.getvalue(), (error, out.getvalue())
      else:
        assert not error, (error, out.getvalue())
  return out.getvalue()


def encode(text, bpe):
  data = text.encode()
  if not bpe:
    return list(data)
  # The two rules learn ab and abab. Match a field at a time.
  ids = []
  while data:
    if data.startswith(b"abab"):
      ids.append(257)
      data = data[4:]
    elif data.startswith(b"ab"):
      ids.append(256)
      data = data[2:]
    else:
      ids.append(data[0])
      data = data[1:]
  return ids


def batch(rows, bpe):
  parts = [(encode(p, bpe), encode(c, bpe)) for p, c in rows]
  width = max(len(p) + len(c) - 1 for p, c in parts)
  x = torch.zeros(len(rows), width, dtype=torch.long)
  y = torch.full_like(x, -100)
  for i, (p, c) in enumerate(parts):
    x[i, :len(p) + len(c) - 1] = torch.tensor(p + c[:-1])
    y[i, len(p) - 1:len(p) + len(c) - 1] = torch.tensor(c)
  return x, y


def compare(folder, kernel, bpe, bf16):
  torch.manual_seed(73)
  config = dict(width=16, layers=2, heads=2, ff_width=37, context=12,
    vocab_size=258 if bpe else 256, tie_embeddings=bpe)
  initial = api.create_kernel_transformer("cpu", ops, config) if kernel else api.create_transformer(options=config)
  source, data, trained = [folder / name for name in ("base.pt", "examples.jsonl", "model.pt")]
  api.save_model(initial, str(source), vocab=vocab if bpe else b"")
  # Include a large unselected field crossing the file reader's block.
  rows = [{"q": p, "a": c, "id": i, "extra": [None, i]} for i, (p, c) in enumerate(pairs)]
  rows[0]["metadata"] = "x" * 65535
  data.write_bytes("\r\n".join(json.dumps(row, ensure_ascii=i % 2 == 0)
    for i, row in enumerate(rows)).encode())
  before = source.read_bytes(), data.read_bytes()
  model = reference(**config, kernel=kernel)
  model.load_state_dict(initial.state_dict())
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.002)
  step = 0
  reports = []
  for epoch in range(3):
    weighted, tokens = 0.0, 0
    for start in range(0, len(pairs), 3):
      step += 1
      rate = 0.001 * step if step <= 2 else 0.0002 + 0.0009 * (1 + math.cos(math.pi * (step - 2) / 4))
      optimizer.param_groups[0]["lr"] = rate
      optimizer.zero_grad(set_to_none=True)
      x, y = batch(pairs[start:start + 3], bpe)
      count = (y != -100).sum()
      total = torch.zeros(())
      for a, b in zip(x.split(2), y.split(2), strict=True):
        with torch.autocast("cpu", dtype=torch.bfloat16, enabled=bf16):
          scores = predict(model, a, kernel)
          loss = functional.cross_entropy(scores.flatten(0, 1), b.flatten(), reduction="sum") / count
        loss.backward()
        total += loss.detach()
      torch.nn.utils.clip_grad_norm_(model.parameters(), 0.25, error_if_nonfinite=True)
      optimizer.step()
      weighted += total.item() * count.item()
      tokens += count.item()
    reports.append(f"epoch {epoch+1} updates {step} rows 5 tokens {tokens} completion loss {weighted/tokens:.8f}")
  expected = dict(model.state_dict())
  options = {**settings, "GOO_PRECISION": "bf16" if bf16 else "fp32"}
  for program in [None, native] if native else [None]:
    output = run([source, data, trained], options, program)
    assert output.splitlines() == reports, (output, reports)
    saved = read(trained)
    assert saved["dimensions"] == config and saved.get("bpe_vocab", b"") == (vocab if bpe else b"")
    exact(saved["weights"], expected)
    loaded = api.load_model(str(trained))
    exact(loaded.state_dict(), model.state_dict())
    assert (loaded["tokens"].weight is loaded["head"].weight) == bpe
    assert api.generate_bytes(loaded, b"ab", 2)[0].startswith(b"ab")
    assert before == (source.read_bytes(), data.read_bytes())
  print("kernel" if kernel else "default", "bpe" if bpe else "raw", options["GOO_PRECISION"],
    "weighted loss, tokenizer and all parameters matched", reports[-1])


def errors(folder):
  source, data, trained = [folder / name for name in ("base.pt", "examples.jsonl", "model.pt")]
  api.save_model(api.create_model(), str(source))
  trained.write_bytes(b"previous")
  valid = b'{"prompt":"a","completion":"b"}\n'
  data.write_bytes(valid)
  original = source.read_bytes()

  def reject(reason, args=None, program=None, **options):
    before = data.read_bytes()
    run(args or [source, data, trained], options, program, error=reason)
    assert trained.read_bytes() == b"previous"
    assert original == source.read_bytes() and before == data.read_bytes()

  for key, value in [
    ("GOO_EPOCHS", "0"), ("GOO_BATCH_SIZE", "4097"), ("GOO_MICRO_BATCH_SIZE", "17"),
    ("GOO_LEARNING_RATE", "inf"), ("GOO_OPTIMIZER", "clipped_sgd"), ("GOO_CUDA_GRAPH", "1"),
    ("GOO_SAVE_EVERY", "1"), ("GOO_SAVE_STATE", "x"), ("GOO_CHECKPOINT", "x"),
    ("GOO_BEST_STATE", "x"), ("GOO_RESUME", "x"), ("GOO_PRECISION", "other"),
  ]:
    reject(key, **{key: value})
  reject("distinct nonempty", GOO_PROMPT_FIELD="")
  reject("distinct nonempty", GOO_COMPLETION_FIELD="prompt")
  reject("fine_tune BASE", args=[source, data])
  for pair in [[source, data, data], [source, data, source], [source, source, trained]]:
    reject("distinct", args=pair)
  link = folder / "alias"
  link.hardlink_to(source)
  reject("distinct", args=[source, data, link])
  link.unlink()
  link.symlink_to(data)
  reject("distinct", args=[source, data, link])
  link.unlink()
  data.write_bytes(b"")
  reject("at least one record")
  for bad in [b"\xff", b"null", b"[", b"\n", b"{}", b'{"prompt":"a","completion":1}',
      b'{"prompt":"","completion":"a"}', b'{"prompt":"x","completion":""}']:
    data.write_bytes(valid * 2 + bad)
    reject("line 3", GOO_BATCH_SIZE="2")
  if native:
    reject("line 3", GOO_BATCH_SIZE="2", program=native)
  data.write_bytes(valid * 2 + valid.replace(b'"b"', b'"' + b"b" * 17 + b'"'))
  reject("lines 3-3", GOO_BATCH_SIZE="2")
  data.write_bytes(valid.replace(b'"b"', b'"' + b"b" * (2 * 1024**2) + b'"'))
  reject("batch exceeds 2 MiB")
  data.write_bytes(valid)
  model = api.create_model()
  model["head"].bias.data[0] = float("nan")
  api.save_model(model, str(source))
  original = source.read_bytes()
  reject("nonfinite completion loss")
  api.save_model(api.create_model(), str(source))
  original = source.read_bytes()
  step = torch.optim.AdamW.step

  def corrupt(optimizer):
    step(optimizer)
    optimizer.param_groups[0]["params"][0].data.fill_(float("inf"))

  with patch.object(torch.optim.AdamW, "step", corrupt):
    reject("nonfinite parameter")
  with patch.object(torch, "save", side_effect=OSError("storage unavailable")):
    try:
      run([source, data, trained], {})
    except OSError as failure:
      assert str(failure) == "storage unavailable"
    else:
      raise AssertionError("lost a save error")
  assert trained.read_bytes() == b"previous"
  print("invalid settings, aliases, late data errors and failed writes preserved previous files")


def restart_as_model(folder):
  source, data, trained = [folder / name for name in ("run.pt", "colors.jsonl", "colors.pt")]
  rows = [("sky: ", "blue\n"), ("grass: ", "green\n"), ("fire: ", "red\n"), ("snow: ", "white\n")]
  data.write_text("".join(json.dumps(dict(prompt=p, completion=c)) + "\n" for p, c in rows))
  with patch.dict(os.environ, {**clean, "GOO_SAVE_STATE": str(source), "GOO_STEPS": "8"}, clear=True):
    api.main()
  # The full state already has AdamW moments. A fresh run must agree
  # with the same initialization exported without any optimizer state.
  initial = folder / "initial.pt"
  api.save_model(api.load_model(str(source)), str(initial))
  options = dict(GOO_EPOCHS="128", GOO_BATCH_SIZE="4")
  output = run([source, data, trained], options)
  lines = output.splitlines()
  assert len(lines) == 128 and float(lines[0].split()[-1]) > 1 and float(lines[-1].split()[-1]) < 0.1
  independent = read(trained)
  run([initial, data, trained], options, native)
  exact(independent, read(trained))
  source.unlink()
  initial.unlink()
  data.unlink()
  model = api.load_model(str(trained))
  for p, c in rows:
    assert api.generate_bytes(model, p.encode(), max_new_tokens=8, stop_id=10)[0] == (p + c).encode()
  print("fresh optimizer and all four generated answers matched after removing inputs")


if __name__ == "__main__":
  with tempfile.TemporaryDirectory(dir=root) as directory:
    folder = Path(directory)
    compare(folder, False, False, False)
    compare(folder, False, True, False)
    if native:
      compare(folder, True, True, False)
    compare(folder, False, False, True)
    errors(folder)
    restart_as_model(folder)
