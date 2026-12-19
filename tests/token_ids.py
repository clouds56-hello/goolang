"""PyTorch and Python struct references for unsigned token IDs."""

from contextlib import redirect_stdout
import copy
import importlib.util
from io import StringIO
import json
import math
import os
from pathlib import Path
import struct
import subprocess
import sys
from unittest.mock import patch

import torch
import torch.nn.functional as functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from byte_lm import kernel_control, reference
from training_batches import observe, shard_batches, verify


def load_api(path):
  spec = importlib.util.spec_from_file_location("byte_lm", path)
  api = importlib.util.module_from_spec(spec)
  spec.loader.exec_module(api)
  return api


torch.set_num_threads(1)
root = Path(sys.argv[1]).resolve().parent
native = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
sys.path.insert(0, str(root))
bytecode = load_api(sys.argv[1])
apis = [bytecode]
kernels = [None]
if native:
  import train_ops
  kernels.append(train_ops)
  apis.append(load_api(root / "ext/byte_lm.so"))

small = root / "words.bin"
large = root / "ints.bin"
manifest = root / "packed.json"
state = root / "packed.pt"
first = [1, 257, 7, 511, 42, 256, 3, 300] * 8
second = [(i * 71 + 19) % 512 for i in range(99)]
small.write_bytes(struct.pack("<64H", *first))
large.write_bytes(struct.pack("<99I", *second))
parts = [{"path": small.name, "format": "u16le"}, {"path": large.name, "format": "u32le"}]
manifest.write_text(json.dumps(parts), encoding="utf-8")


def rejects(fn, reason=""):
  with redirect_stdout(StringIO()) as output:
    try:
      fn()
    except (AssertionError, RuntimeError):
      assert reason in output.getvalue(), (reason, output.getvalue())
      return
  raise AssertionError("expected failure " + reason)


def buffers(api):
  for fmt, code, last in [("u16le", "H", 65535), ("u32le", "I", 262143)]:
    values = first + [0, 255, 256, last - 1, last]
    raw = struct.pack(f"<{len(values)}{code}", *values)
    staging = []
    frombuffer = torch.frombuffer

    def keep(data, **kwargs):
      staging.append(data)
      return frombuffer(data, **kwargs)

    def rows(data, size=last + 1):
      return api.packed_sequences(data, fmt, size, "cpu")

    with patch.object(torch, "frombuffer", keep):
      result = rows(raw)
    assert len(staging) == 1
    memoryview(staging[0]).cast("B")[:] = bytes(len(raw))
    expected = torch.tensor(values).unfold(0, 17, 1)
    torch.testing.assert_close(result, expected, check_stride=True, rtol=0, atol=0)
    assert result.untyped_storage().nbytes() == 8 * len(values)
    rejects(lambda: rows(raw, last))
    rejects(lambda: rows(raw[:-1]))
    rejects(lambda: rows(raw[:16 * struct.calcsize(code)]))
    rejects(lambda: rows(raw, 262145))
  rejects(lambda: api.packed_sequences(small.read_bytes(), "text", 512, "cpu"))
  assert api.create_model("cpu")["tokens"].num_embeddings == 256
  rejects(lambda: api.create_token_model("cpu", 1))
  rejects(lambda: api.create_token_model("cpu", 262145))


def check_model(api, ops):
  torch.manual_seed(471)
  if ops is None:
    model = api.create_token_model("cpu", 512)
    baseline = copy.deepcopy(model)
  else:
    assert api.create_kernel_model("cpu", ops)["head"].out_features == 256
    model = api.create_token_kernel_model("cpu", ops, 512)
    baseline = kernel_control(model, "cpu")
  assert model["tokens"].weight.shape == model["head"].weight.shape == (512, 32)
  rows = api.packed_sequences(small.read_bytes(), "u16le", 512, "cpu")
  x, y = rows[:4, :-1], rows[:4, 1:]
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
  control = torch.optim.AdamW(baseline.parameters(), lr=0.003)
  for bf16 in [False, True]:
    control.zero_grad(set_to_none=True)
    with torch.autocast("cpu", dtype=torch.bfloat16, enabled=bf16):
      expected = reference(baseline, x, ordered=ops is not None)
      torch.testing.assert_close(api.logits(model, x), expected)
      loss = functional.cross_entropy(expected.transpose(1, 2), y)
    loss.backward()
    control.step()
    torch.testing.assert_close(api.train_adamw(model, optimizer, x, y, bf16), loss)
    for name, p in model.named_parameters():
      other = baseline.get_parameter(name)
      torch.testing.assert_close(p.grad, other.grad)
      torch.testing.assert_close(p, other)

  # Each prediction sees only its own shard and at most 16 previous IDs.
  baseline.eval()
  with torch.no_grad():
    for path, fmt, files in [
      (small, "u16le", [first]), (large, "u32le", [second]), (manifest, "shards", [first, second]),
    ]:
      losses = []
      for ids in files:
        data = torch.tensor(ids)
        for end in range(1, len(ids)):
          prefix = data[max(0, end - 16):end].unsqueeze(0)
          scores = reference(baseline, prefix)[:, -1, :].double()
          losses.append(functional.cross_entropy(scores, data[end:end + 1]).item())
      target = math.fsum(losses) / len(losses)
      for chunk in [1, 65536]:
        stats = api.evaluate(model, str(path), fmt, "", chunk)
        assert stats["tokens"] == len(losses)
        assert stats["batches"] == sum((len(ids) - 1) // 16 for ids in files)
        assert math.isclose(stats["loss"], target, abs_tol=2e-6), (stats, target)
        assert math.isclose(stats["perplexity"], math.exp(target), rel_tol=2e-6)
  print(api.__file__, "kernel" if ops else "default",
    "checked packed logits, gradients, updates and 161 held-out predictions", flush=True)


for api in apis:
  buffers(api)
  for ops in kernels:
    check_model(api, ops)


settings = {
  "GOO_DEVICE": "cpu",
  "GOO_CUDA_GRAPH": "0",
  "GOO_TIMING": "0",
  "GOO_PRECISION": "fp32",
  "GOO_MODEL": "default",
  "GOO_OPTIMIZER": "adamw",
  "GOO_SEED": "42",
  "GOO_VOCAB_SIZE": "512",
  "GOO_LOSS_LAYOUT": "sequence",
  "GOO_SAMPLER": "shuffle",
  "GOO_SHUFFLE_BATCHES": "3",
  "GOO_CHUNK_CHARS": "65536",
  "GOO_CORPUS": str(manifest),
  "GOO_CORPUS_FORMAT": "shards",
  "GOO_STEPS": "1",
  "GOO_RESUME": "",
  "GOO_SAVE_STATE": str(state),
  "GOO_SAVE_EVERY": "0",
  "GOO_CHECKPOINT": "",
  "GOO_EVAL_CORPUS": "",
  "GOO_EVAL_EVERY": "0",
}


def run(config, host=False):
  env = {**settings, **config}
  if host and native:
    result = subprocess.run([native], env={**os.environ, **env, "PYTHONPATH": str(root)},
      text=True, capture_output=True)
    assert result.returncode == 0, result.stdout + result.stderr
    return None
  return observe(bytecode.main, env, int(env["GOO_VOCAB_SIZE"]))


def load():
  return torch.load(state, map_location="cpu", weights_only=True)


def check_training(config, splits):
  steps = 13
  if config["GOO_SAMPLER"] == "random":
    # The random sampler draws a fixed probe before the first update.
    torch.manual_seed(42)
    bytecode.create_token_model("cpu", 512)
    rows = torch.tensor(second).unfold(0, 17, 1)
    torch.randint(len(rows), (16,))
    expected = [(0, rows[torch.randint(len(rows), (16,))]) for _ in range(steps)]
  else:
    source = [first, second] if config.get("GOO_CORPUS_FORMAT") != "u16le" else [first]
    sampler = shard_batches(source, config["GOO_SAMPLER"] == "shuffle")
    expected = [next(sampler) for _ in range(steps)]
  verify(run({**config, "GOO_CHUNK_CHARS": "1", "GOO_STEPS": str(steps)}), expected)
  control = load()
  assert control["settings"]["vocab_size"] == 512
  assert control["model"]["head.weight"].shape == (512, 32)
  for index, split in enumerate(splits):
    left = run({**config, "GOO_STEPS": str(split)}, host=index % 2 == 1)
    if left is not None:
      verify(left, expected[:split])
    resume = {
      **config, "GOO_RESUME": str(state), "GOO_STEPS": str(steps - split), "GOO_CHUNK_CHARS": "7",
    }
    right = run(resume, host=index % 2 == 0)
    if right is not None:
      verify(right, expected[split:])
    after = load()
    assert after["step"] == steps
    for key in ["probe", "labels", "model", "optimizer", "cpu_rng"]:
      torch.testing.assert_close(after[key], control[key], rtol=0, atol=0)
  print(config["GOO_SAMPLER"], config.get("GOO_CORPUS_FORMAT", "shards"),
    "matched 13 batches, restored tensors and RNG", flush=True)


single = {"GOO_CORPUS": str(small), "GOO_CORPUS_FORMAT": "u16le"}
packed = {"GOO_CORPUS": str(large), "GOO_CORPUS_FORMAT": "u32le"}
check_training({**packed, "GOO_SAMPLER": "random"}, [4])
check_training({**single, "GOO_SAMPLER": "stream", "GOO_PRECISION": "bf16"}, [2, 3])
check_training({"GOO_SAMPLER": "stream"}, [3, 8])
check_training({
  "GOO_SAMPLER": "shuffle", "GOO_MODEL": "kernel" if native else "default",
}, [1, 4, 7, 9])


def check_width():
  path = root / "wide.bin"
  ids = [0, 1, 65535, 65536, 65539, 256] * 3
  path.write_bytes(struct.pack("<18I", *ids))
  cfg = {
    **packed, "GOO_CORPUS": str(path), "GOO_SAMPLER": "stream", "GOO_VOCAB_SIZE": "65540",
    "GOO_CHUNK_CHARS": "1", "GOO_EVAL_CORPUS": str(small), "GOO_EVAL_FORMAT": "u16le",
  }
  verify(run(cfg), [(0, torch.tensor(ids).unfold(0, 17, 1))])
  saved = load()
  assert saved["model"]["tokens.weight"].size(0) == 65540
  assert saved["model"]["head.weight"].size(0) == 65540
  assert saved["optimizer"]["state"][0]["exp_avg"][65539].abs().max().item() > 0
  print("Trained through ID 65539 and evaluated 16-bit input with the same model", flush=True)


check_width()


def invalid(config, reason):
  previous = state.read_bytes()
  with patch.dict(os.environ, {**settings, **config}):
    rejects(bytecode.main, reason)
  assert state.read_bytes() == previous


def check_errors():
  run({})
  for size in ["", "-1", "1", "1.5", "262145", "4294967298"]:
    invalid({"GOO_VOCAB_SIZE": size}, "GOO_VOCAB_SIZE")
  invalid({**packed, "GOO_CORPUS": ""}, "requires a packed token file")
  invalid({**single, "GOO_VOCAB_SIZE": "511"}, "token ID 511")
  invalid({"GOO_CORPUS_FORMAT": "text", "GOO_CORPUS": "", "GOO_VOCAB_SIZE": "2"}, "token ID")
  bad = root / "bad.bin"
  config = {**packed, "GOO_CORPUS": str(bad)}
  for count in [0, 16]:
    bad.write_bytes(bytes(4 * count))
    invalid(config, "at least 17 token IDs")
  for extra in [1, 2, 3]:
    bad.write_bytes(large.read_bytes() + bytes(extra))
    invalid(config, "incomplete 4-byte token")
  model = bytecode.create_token_model("cpu", 512)
  for value in [512, 65536, 0x80000000, 0xffffffff]:
    bad.write_bytes(struct.pack("<17I", *([0] * 16 + [value])))
    for sampler in ["random", "stream", "shuffle"]:
      invalid({**config, "GOO_SAMPLER": sampler}, f"token ID {value}")
    rejects(lambda: bytecode.evaluate(model, str(bad), "u32le", "", 1), f"token ID {value}")
    assert model.training

  # A 1-ID read must stop after the first 16 rows plus their overlap.
  bad.write_bytes(struct.pack("<33I", *first[:32], 512))
  config.update(GOO_SAMPLER="stream", GOO_CHUNK_CHARS="1")
  handles = []
  reads = []
  original = open

  def track(path, mode="r", *args, **kwargs):
    file = original(path, mode, *args, **kwargs)
    if path == str(bad) and mode == "rb":
      read = file.read

      def bounded(size=-1):
        reads.append(size)
        assert size == 4
        return read(size)

      file.read = bounded
      handles.append(file)
    return file

  with patch("builtins.open", track):
    run(config)
    assert reads == [4] * 32
    invalid({**config, "GOO_STEPS": "2"}, "token ID 512")
  assert len(handles) == 2 and all(file.closed for file in handles)

  run(single)
  resume = {**single, "GOO_RESUME": str(state)}
  invalid({**resume, "GOO_VOCAB_SIZE": "513"}, "settings or corpus")
  invalid({**resume, "GOO_CORPUS_FORMAT": "u32le"}, "settings or corpus")
  broken = root / "broken.pt"
  for reason, select, field, value in [
    ("probe token IDs", lambda s: s["probe"], (0, 0), 512),
    ("probe token IDs", lambda s: s["labels"], (0, 0), -1),
    ("shuffle token IDs", lambda s: s["cursor"]["pending"]["rows"], (0, 0), 513),
    ("packed position", lambda s: s["cursor"]["reader"], "position", 1),
    ("packed position", lambda s: s["cursor"]["reader"], "position", 130),
    ("packed stream buffer", lambda s: s["cursor"], "queued", torch.zeros(3, dtype=torch.uint8)),
  ]:
    saved = load()
    select(saved)[field] = value
    torch.save(saved, broken)
    invalid({**resume, "GOO_RESUME": str(broken)}, reason)
  print("Verified ID ranges, lengths, read bounds, cleanup and incompatible restarts", flush=True)


check_errors()
