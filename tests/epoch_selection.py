"""Check selection against separate training prefixes and recover from late failures."""

import json
import math
from pathlib import Path
import sys
import tempfile
from unittest.mock import patch

import torch
from torch.nn import functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from fine_tune import api, batch, native, read, root, run, vocab
from transformer_reference import exact, predict, reference


def write(path, rows):
  path.write_text("".join(json.dumps(dict(prompt=p, completion=c)) + "\n" for p, c in rows),
    encoding="utf-8")


def compare(folder, bpe):
  source, data, valid, output = [folder / name for name in ("base", "train", "valid", "model")]
  args = [source, data, output]
  torch.manual_seed(42)
  config = dict(width=16, layers=2, heads=2, ff_width=31, context=8,
    vocab_size=258 if bpe else 256, tie_embeddings=bpe)
  kernel = bpe and native is not None
  if kernel:
    initial = api.create_kernel_transformer("cpu", sys.modules["train_ops"], config)
  else:
    initial = api.create_transformer(options=config)
  api.save_model(initial, str(source), vocab=vocab if bpe else b"")
  held = [("ab", "abab"), ("q=", "abab")] if bpe else [("z=", "z"), ("d=", "d")]
  write(data, [("a", "abab"), ("b", "abab"), ("x=", "abab")] if bpe else [("x=", "x"), ("y=", "y")])
  write(valid, held)
  original = [path.read_bytes() for path in (source, data, valid)]
  options = dict(GOO_BATCH_SIZE="2", GOO_EPOCHS="3", GOO_ACTIVATION_CHECKPOINTING="1")
  control = reference(**config, kernel=kernel)
  checkpoints = []
  losses = []
  for count in range(1, 4):
    reports = run(args, {**options, "GOO_EPOCHS": str(count)}).splitlines()
    checkpoint = read(output)
    checkpoints.append(checkpoint)
    control.load_state_dict(checkpoint["weights"])
    x, y = batch(held, bpe)
    with torch.no_grad():
      scores = predict(control.eval(), x, kernel)
      loss = functional.cross_entropy(scores.transpose(1, 2), y, reduction="none")
    losses.append(loss.double().sum().item() / y.ne(-100).sum().item())

  options["GOO_EVAL_RECORDS"] = str(valid)
  plain = run(args, options).splitlines()
  assert plain[::2] == reports and len(plain) == 6
  exact(checkpoints[-1], read(output))
  assert run(args, {**options, "GOO_SELECT_EPOCH": "last"}).splitlines() == plain
  exact(checkpoints[-1], read(output))
  for i, entry in enumerate(plain[1::2]):
    score = json.loads(entry.removeprefix(f"epoch {i + 1} validation "))
    assert math.isclose(score["loss"], losses[i], rel_tol=1e-6), (score, losses)
  winner = losses.index(min(losses))
  for program in [None, native] if native else [None]:
    output.write_bytes(b"previous")
    lines = run(args, {**options, "GOO_SELECT_EPOCH": "best"}, program).splitlines()
    assert lines == [*plain, f"selected epoch {winner + 1}"], lines
    exact(checkpoints[winner], read(output))
    assert output.stat().st_mode & 0o777 == 0o600
    model = api.load_model(str(output))
    assert (model["head"].weight is model["tokens"].weight) == bpe
    assert api.bpe_vocabulary(model) == (vocab if bpe else b"")
  assert [path.read_bytes() for path in (source, data, valid)] == original
  print("bpe" if bpe else "bytes", "validation", losses, "matched prefix", winner + 1)


def select_with_scores(args, valid, losses, error=None):
  # Stub only the validation reduction. All training and saves still run.
  cross_entropy = functional.cross_entropy
  scores = iter(losses)

  def score(*inputs, **kwargs):
    result = cross_entropy(*inputs, **kwargs)
    if kwargs.get("reduction") == "none":
      return torch.full_like(result, next(scores), dtype=torch.float64)
    return result

  with patch.object(functional, "cross_entropy", score):
    return run(args, dict(GOO_SELECT_EPOCH="best", GOO_EVAL_RECORDS=str(valid),
      GOO_EPOCHS=str(len(losses))), error=error)


def decisions(folder):
  source, data, valid, output = [folder / name for name in ("base", "train", "valid", "model")]
  api.save_model(api.create_model(), str(source))
  write(data, [("x", "y")])
  write(valid, [("a", "b")])
  args = [source, data, output]
  for scores, winner in [
    ([1., 1., 1.], 1),
    ([1., 1. - 1e-12, 1. - 1e-12], 2),
    ([3., 2., 1.], 3),
  ]:
    run(args, {"GOO_EPOCHS": str(winner)})
    expected = read(output)
    log = select_with_scores(args, valid, scores)
    assert log.splitlines()[-1] == f"selected epoch {winner}"
    exact(expected, read(output))
  print("earliest ties, unrounded scores and last-epoch selection matched")


def failures(folder):
  source, data, valid, output = [folder / name for name in ("base", "train", "valid", "model")]
  args = [source, data, output]
  output.write_bytes(b"previous")
  files = set(folder.iterdir())
  before = source.read_bytes()

  def preserved():
    assert output.read_bytes() == b"previous"
    assert source.read_bytes() == before
    assert files == set(folder.iterdir()), set(folder.iterdir()) - files

  for options, reason in [
    (dict(GOO_SELECT_EPOCH="best"), "requires GOO_EVAL_RECORDS"),
    (dict(GOO_SELECT_EPOCH="first"), "GOO_SELECT_EPOCH"),
    (dict(GOO_SELECT_EPOCH="best", GOO_EVAL_RECORDS=str(data)), "distinct file"),
    (dict(GOO_SELECT_EPOCH="best", GOO_EVAL_RECORDS=str(output)), "distinct file"),
  ]:
    assert "updates" not in run(args, options, error=reason)
    preserved()

  select_with_scores(args, valid, [1., float("nan")], "nonfinite completion loss")
  preserved()
  save = torch.save
  for file, content, reason in [
    (data, b"{}\n", "line 2"), (valid, b"{}\n", "line 2"),
    (data, data.read_bytes(), "changed during fine-tuning"),
    (valid, valid.read_bytes(), "changed during validation"),
  ]:
    original = file.read_bytes()

    def change(*args, **kwargs):
      save(*args, **kwargs)
      assert output.read_bytes() == b"previous"
      file.write_bytes(original + content)

    with patch.object(torch, "save", change):
      select_with_scores(args, valid, [1., 2.], reason)
    file.write_bytes(original)
    preserved()

  saved = 0

  def fail_second(*args, **kwargs):
    nonlocal saved
    saved += 1
    save(*args, **kwargs)
    if saved == 2:
      raise OSError("failed second save")

  with patch.object(torch, "save", fail_second):
    try:
      select_with_scores(args, valid, [2., 1.])
    except OSError as failure:
      assert str(failure) == "failed second save"
    else:
      raise AssertionError("lost a save error")
  preserved()

  # A corrupt unused embedding can evade the final validation loss.
  step = torch.optim.AdamW.step
  steps = 0

  def corrupt(optimizer):
    nonlocal steps
    step(optimizer)
    steps += 1
    if steps == 2:
      optimizer.param_groups[0]["params"][0].data[-1].fill_(float("inf"))

  with patch.object(torch.optim.AdamW, "step", corrupt):
    select_with_scores(args, valid, [1., 2.], "nonfinite parameter")
  preserved()

  try:
    select_with_scores([source, data, folder], valid, [2., 1.])
  except IsADirectoryError:
    pass
  else:
    raise AssertionError("replaced a directory")
  preserved()
  if native:
    options = dict(GOO_SELECT_EPOCH="best", GOO_EVAL_RECORDS=str(valid), GOO_EPOCHS="2")
    run([source, data, folder], options, native, error="IsADirectoryError")
    preserved()
    valid.write_bytes(b"{}\n")
    run(args, options, native, error="line 1")
    preserved()
  print("settings, changed data, failed validation, nonfinite weights, save and publication failures passed")


with tempfile.TemporaryDirectory(dir=root) as directory:
  folder = Path(directory)
  compare(folder, False)
  compare(folder, True)
  decisions(folder)
  failures(folder)
