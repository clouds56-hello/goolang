"""Select the best validation checkpoint and resume both saved states."""

from contextlib import redirect_stdout
from copy import deepcopy
from io import StringIO
import json
import math
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile
from unittest.mock import patch

import torch
from torch.nn import functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import load
from transformer_reference import exact, predict, reference

modules = Path(sys.argv[1]).resolve().parent
native = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
bytecode = load("byte_lm", sys.argv[1])
apis = [bytecode]
if native:
  sys.path.insert(0, str(modules))
  sys.modules["train_ops"] = load("train_ops", modules / "train_ops.so")
  apis.append(load("byte_lm", modules / "ext/byte_lm.so"))
torch.set_num_threads(1)
scratch = tempfile.TemporaryDirectory(dir=modules)
root = Path(scratch.name)
source, valid = root / "train.txt", root / "held_out.txt"
latest, best, weights = root / "latest.pt", root / "best.pt", root / "weights.pt"
source.write_bytes(b"abbababbaabbbbaaaabbaaa\n" * 5)
valid.write_bytes(b"An unrelated sentence with none of the original words.\n")
base_env = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
base_env.update(PYTHONPATH=str(modules), GOO_DEVICE="cpu", GOO_CONTEXT="5", GOO_WIDTH="16",
  GOO_BATCH_SIZE="5", GOO_MICRO_BATCH_SIZE="3", GOO_CORPUS=str(source), GOO_SEED="42",
  GOO_SAMPLER="shuffle", GOO_SHUFFLE_BATCHES="2", GOO_LEARNING_RATE="0.03",
  GOO_MAX_GRAD_NORM="1.0", GOO_TIE_EMBEDDINGS="1", GOO_EVAL_CORPUS=str(valid),
  GOO_EVAL_EVERY="2", GOO_SAVE_STATE=str(latest), GOO_BEST_STATE=str(best),
  GOO_CHECKPOINT=str(weights))


def run(steps, executable=False, **settings):
  env = {**base_env, "GOO_STEPS": str(steps), **settings}
  if executable and native:
    result = subprocess.run([native], cwd=root, env=env, text=True, capture_output=True)
    assert result.returncode == 0, result.stdout + result.stderr
    return result.stdout
  with patch.dict(os.environ, env, clear=True), redirect_stdout(StringIO()) as output:
    bytecode.main()
  return output.getvalue()


def read(path):
  return torch.load(path, map_location="cpu", weights_only=True)


def training(state):
  return {k: v for k, v in state.items() if k != "best_validation"}


def independent_loss(state):
  model = reference(256, 16, 4, 1, 32, False, context=5, tie_embeddings=True)
  model.load_state_dict(state["model"])
  model.eval()
  rows = torch.tensor(list(valid.read_bytes())).unfold(0, 6, 1)
  with torch.no_grad():
    logits = predict(model, rows[:, :-1], False)
    scores = torch.cat([logits[0, :-1], logits[:, -1]])
    labels = torch.cat([rows[0, 1:-1], rows[:, -1]])
    assert len(labels) == valid.stat().st_size - 1
    return functional.cross_entropy(scores, labels, reduction="none").double().mean().item()


# Train without selection to obtain every eligible model, including
# the final partial interval. A shuffled group is split by a save.
control = {}
losses = {}
for step in (2, 4, 6, 7):
  run(step, GOO_BEST_STATE="", GOO_EVAL_CORPUS="", GOO_EVAL_EVERY="0")
  control[step] = read(latest)
  assert "best_validation" not in control[step]
  losses[step] = independent_loss(control[step])

winner = min(losses, key=losses.get)
reports = run(7, GOO_SAVE_EVERY="2")
assert [int(n) for n in re.findall(r"step (\d+)  validation loss", reports)] == list(control)
selected, final = read(best), read(latest)
record = selected["best_validation"]
assert record == final["best_validation"]
assert record["step"] == selected["step"] == winner and winner < 7, losses
assert record["tokens"] == valid.stat().st_size - 1
assert math.isclose(losses[winner], record["loss"], abs_tol=2e-6)
exact(training(selected), control[winner])
exact(training(final), control[7])
exact(read(weights), control[7]["model"])
for api in apis:
  model = api.load_checkpoint(str(best))
  exact(model.state_dict(), control[winner]["model"])
  assert model["tokens"].weight is model["head"].weight
  assert api.evaluate_batched(model, str(valid), batch_size=3)["loss"] == record["loss"]
  assert api.generate_bytes(model, b"ab", max_new_tokens=2)[0].startswith(b"ab")
print("independent validation losses", losses, "winner", winner, flush=True)

# Resuming the selected state or the latest state gives the same
# optimizer, shuffle cursor, random generators and subsequent weights.
run(7 - winner, executable=True, GOO_RESUME=str(best), GOO_BEST_STATE="")
exact(read(latest), control[7])
run(4)
partial = read(latest)
exact(training(partial), control[4])
output = run(3, executable=True, GOO_RESUME=str(latest), GOO_CHUNK_CHARS="1")
assert "restored best validation loss" in output
exact(read(latest), final)
exact(read(best), selected)
print("shuffled cross-host restarts from the selected and latest models passed", flush=True)


def rejected(**options):
  contents = {path: path.read_bytes() for path in [source, valid, best, latest, weights]}
  with patch.object(torch.optim.AdamW, "step", side_effect=LookupError("premature update")):
    try:
      run(1, **options)
    except (AssertionError, RuntimeError, TypeError, ValueError):
      pass
    else:
      raise AssertionError(f"accepted {options}")
  for path, data in contents.items():
    assert path.read_bytes() == data


rejected(GOO_EVAL_CORPUS="", GOO_EVAL_EVERY="0")
for path in [source, valid, latest, weights]:
  rejected(GOO_BEST_STATE=str(path))
rejected(GOO_BEST_STATE=str(best), GOO_RESUME=str(best))
alias = root / "alias"
alias.symlink_to(valid)
rejected(GOO_BEST_STATE=str(alias))
hard = root / "link"
os.link(source, hard)
rejected(GOO_BEST_STATE=str(hard))
bad = root / "invalid.pt"
for key, value in [
  ("loss", None), ("loss", 2), ("loss", -1.0), ("loss", math.inf), ("loss", math.nan),
  ("step", 0), ("step", 8), ("step", True), ("tokens", 0), ("tokens", 1.0),
  ("dataset", {}), ("step", None),
]:
  invalid = deepcopy(final)
  if value is None:
    del invalid["best_validation"][key]
  else:
    invalid["best_validation"][key] = value
  torch.save(invalid, bad)
  rejected(GOO_RESUME=str(bad))
other = root / "other.txt"
other.write_bytes(valid.read_bytes())
rejected(GOO_RESUME=str(latest), GOO_EVAL_CORPUS=str(other))
rejected(GOO_RESUME=str(latest), GOO_EVAL_FORMAT="jsonl")
valid.write_bytes(valid.read_bytes() + b"new records")
rejected(GOO_RESUME=str(latest))
print("rejected conflicting files, bad records and validation dataset changes", flush=True)

# Keep the score at full precision even when both values print alike.
# Evaluation is the only unreduced loss in the default sequence layout.
cross_entropy = functional.cross_entropy


def forced(score, steps, *, every=1, **settings):
  def changed(*args, **kwargs):
    losses = cross_entropy(*args, **kwargs)
    if kwargs.get("reduction") == "none" and not torch.is_grad_enabled():
      return torch.full_like(losses, score, dtype=torch.float64)
    return losses

  with patch.object(functional, "cross_entropy", changed):
    return run(steps, GOO_SAMPLER="random", GOO_EVAL_EVERY=str(every), **settings)


unselected = root / "nothing.pt"
for bad_score in [math.inf, math.nan]:
  result = forced(bad_score, 2, GOO_BEST_STATE=str(unselected))
  assert not unselected.exists() and result.count("skipping invalid validation loss") == 2
  assert "best_validation" not in read(latest)
# Start selection on a previous state that has no comparison record.
first_run = forced(1.0000004, 2, GOO_RESUME=str(latest))
assert first_run.count("saved best validation state") == 1
assert read(best)["step"] == 3
second_run = forced(1.0000002, 2, GOO_RESUME=str(latest))
assert "validation loss 1.000000" in first_run and "validation loss 1.000000" in second_run
assert read(best)["step"] == 5
before = best.read_bytes()
for bad_score in [math.nan, math.inf, 1.0000002, 1.0000004]:
  forced(bad_score, 1, GOO_RESUME=str(latest))
  assert best.read_bytes() == before and read(latest)["best_validation"]["step"] == 5
fresh = root / "relocated.pt"
forced(1.1, 1, GOO_RESUME=str(latest), GOO_BEST_STATE=str(fresh))
assert not fresh.exists()
forced(0.9, 1, GOO_RESUME=str(latest), GOO_BEST_STATE=str(fresh))
assert read(fresh)["best_validation"]["loss"] < 1.0
print("ties, rounding, nonfinite validation and alternate output paths passed", flush=True)

# When the two files are due together, even a periodic restart point
# must contain the record of that same step. Simulate an interruption.
save = torch.save
periodic = root / "periodic.pt"


def interrupt(state, filename):
  save(state, filename)
  if "step" in state and state["step"] == 4:
    save(state, periodic)
    raise OSError("simulated failed write")


try:
  with patch.object(torch, "save", interrupt):
    forced(1.0, 6, every=2, GOO_SAVE_EVERY="2")
except OSError as error:
  assert str(error) == "simulated failed write"
else:
  raise AssertionError("missed the interruption")
assert read(latest)["step"] == 2
assert read(latest)["best_validation"]["step"] == 2
exact(read(best), read(latest))
assert read(periodic)["step"] == 4
forced(1.0, 4, every=2, GOO_RESUME=str(latest))
interrupted = read(latest)
forced(1.0, 6, every=2)
exact(read(latest), interrupted)


def fail(state, filename):
  save(state, filename)
  raise OSError("failed best write")


before = best.read_bytes()
try:
  with patch.object(torch, "save", fail):
    forced(0.5, 1)
except OSError as error:
  assert str(error) == "failed best write"
else:
  raise AssertionError("missed the failed best write")
assert best.read_bytes() == before
print("periodic restart and atomic replacement on failure passed", flush=True)

# Packed validation shards and a fitted vocabulary. A run saving
# only the selected state must still have complete restart settings.
vocab = root / "codes.bpe"
vocab.write_bytes(b"GBPE\x01a\x00b\x00")
train_ids = root / "train.bin"
eval_ids = root / "eval.bin"
train_ids.write_bytes(struct.pack("<4H", 256, 32, 97, 10) * 23)
eval_ids.write_bytes(struct.pack("<3I", 256, 97, 32) * 11)
training = root / "training.json"
held_out = root / "validation.json"
training.write_text(json.dumps([{"path": train_ids.name, "format": "u16le"}]))
held_out.write_text(json.dumps([{"path": eval_ids.name, "format": "u32le"}]))
packed = dict(GOO_BPE_VOCAB=str(vocab), GOO_CORPUS=str(training), GOO_CORPUS_FORMAT="shards",
  GOO_EVAL_CORPUS=str(held_out), GOO_EVAL_FORMAT="shards", GOO_EVAL_EVERY="0",
  GOO_OPTIMIZER="clipped_sgd" if native else "adamw", GOO_MODEL="kernel" if native else "default",
  GOO_SAMPLER="stream", GOO_SAVE_STATE="", GOO_CHECKPOINT="")
for path in [training, held_out, train_ids, eval_ids, vocab]:
  before = path.read_bytes()
  rejected(GOO_BEST_STATE=str(path), **packed)
  assert path.read_bytes() == before
output = run(3, executable=True, **packed)
assert output.count("  validation loss ") == 1
picked = read(best)
assert picked["step"] == 3 and picked["settings"]["bpe_vocab"] == vocab.read_bytes()
assert picked["best_validation"]["tokens"] == 32
for api in apis:
  model = api.load_checkpoint(str(best))
  assert api.generate_bytes(model, b"abab", max_new_tokens=0) == (b"abab", [256, 256])
  report = api.evaluate_batched(model, str(held_out), format="shards", batch_size=3)
  assert report["loss"] == picked["best_validation"]["loss"]
config = {**packed, "GOO_SAVE_STATE": str(latest), "GOO_BEST_STATE": ""}
run(2, GOO_RESUME=str(best), **config)
restored = read(latest)
run(5, **config)
exact(read(latest), restored)
eval_ids.write_bytes(eval_ids.read_bytes() + struct.pack("<I", 32))
rejected(GOO_RESUME=str(best), GOO_BEST_STATE=str(fresh), **packed)
print("selected-only packed shards, generation, restart and metadata checks passed", flush=True)
