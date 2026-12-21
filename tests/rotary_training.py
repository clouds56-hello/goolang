"""Compare the Goo command with an ordinary DataLoader and Python update loop."""

import argparse
from collections import OrderedDict
from contextlib import redirect_stdout
from copy import deepcopy
from functools import partial
from io import StringIO
import os
from pathlib import Path
import runpy
import subprocess
import sys
from tempfile import TemporaryDirectory
from unittest.mock import patch

import torch
from torch import nn
from torch.nn import functional
from torch.nn.utils.rnn import pad_sequence
from torch.utils.data import DataLoader

parser = argparse.ArgumentParser()
parser.add_argument("root", type=Path)
parser.add_argument("--cuda", action="store_true")
parser.add_argument("--packed", action="store_true")
parser.add_argument("--pairs", action="store_true")
parser.add_argument("--initial", action="store_true")
parser.add_argument("--adapters", action="store_true")
parser.add_argument("--directories", action="store_true")
parser.add_argument("--tokenizer", action="store_true")
args = parser.parse_args()
root = args.root.resolve()
sys.path.insert(0, str(root))
import rotary_lm

sys.path.insert(0, str(Path(__file__).resolve().parent))
from transformer_reference import exact
from rotary_completion import broken_sharing, check_command
from rotary_streaming import check_streams
from rotary_tokens import check_packed
from rotary_pairs import check_pairs, check_text_pairs
from rotary_updates import check_updates
from rotary_initial import check_initial
from rotary_adapter_training import check_adapters
if args.directories:
  from rotary_directory_training import check_directories
if args.tokenizer:
  from rotary_tokenizer import check_tokenizer
  from rotary_text import check_text
sys.path.pop(0)

program = root / "rotary_train.pyc"
executable = root / "trainer"
device = "cuda" if args.cuda else "cpu"
torch.set_num_threads(1)


def flags():
  return (torch.are_deterministic_algorithms_enabled(),
    torch.is_deterministic_algorithms_warn_only_enabled())


def load(path):
  return torch.load(path, weights_only=True)


def run(settings, train, valid, native=False, error=None):
  return command(settings, [train, valid], native, error)


def command(settings, paths, native=False, error=None, *, defaults=True):
  before = flags()
  env = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
  env.update(GOO_DEVICE=device, GOO_DETERMINISTIC="1")
  if defaults:
    env.update(GOO_WIDTH="16", GOO_LAYERS="2", GOO_FF_WIDTH="25", GOO_HEADS="2",
      GOO_SEED="901", GOO_CONTEXT="9", GOO_EPOCHS="2", GOO_BATCH_SIZE="3", GOO_ACCUMULATE="2",
      GOO_LEARNING_RATE="0.003", GOO_MAX_GRAD_NORM="0.25")
  env.update(settings)
  if native:
    result = subprocess.run([executable, *paths], env=env, text=True, capture_output=True)
    assert bool(result.returncode) == bool(error), result
    if error:
      assert error in result.stdout + result.stderr, result
    return result.stdout.splitlines()

  out = StringIO()
  try:
    with patch.dict(os.environ, env, clear=True), redirect_stdout(out):
      with patch.object(sys, "argv", [str(program), *map(str, paths)]):
        runpy.run_path(str(program), run_name="__main__")
  except AssertionError as failure:
    if not error:
      failure.add_note(out.getvalue())
      raise
    assert error in out.getvalue(), (error, out.getvalue())
  else:
    assert not error, error
  finally:
    assert flags() == before
  return out.getvalue().splitlines()


def collate(rows):
  ids = pad_sequence(rows, batch_first=True)
  lengths = torch.tensor([len(row) for row in rows])
  mask = torch.arange(ids.size(1)) < lengths[:, None]
  return ids.to(device), mask.to(device)


def loader(file, shuffle):
  data = torch.tensor(list(file.read_bytes()))
  windows = [data[i:i + 10] for i in range(0, len(data) - 1, 9)]
  return DataLoader(windows, batch_size=3, shuffle=shuffle, collate_fn=collate)


def reference(train, valid, bf16, stream, compact, tied):
  # Use the separately tested decoder, bypassing Goo's collator, epoch
  # loop, validation, checkpoint writer and CLI.
  torch.manual_seed(901)
  vocab = 256 if stream is None else stream.vocab
  model = rotary_lm.make_decoder(vocab, 16, 2, 2, 25, 10, compact, tie_embeddings=tied)
  model.to(device)
  if tied:
    model.tokens.weight = model.head.weight
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
  if stream is None:
    training = loader(train, True)
    held_out = loader(valid, False)
  lines, inputs, updates, checkpoints, offsets = [], [], [], [], []

  def save(epoch, **details):
    state = dict(epoch=epoch, updates=len(updates), model=deepcopy(model.state_dict()),
      optimizer=deepcopy(optimizer.state_dict()), cpu_rng=torch.get_rng_state(), **details)
    if args.cuda:
      state["cuda_rng"] = torch.cuda.get_rng_state()
    checkpoints.append(state)
    offsets.append(len(inputs))

  optimizer.zero_grad(set_to_none=True)
  for epoch in range(3):
    for fitting in ([True, False] if epoch else [False]):
      model.train(fitting)
      if stream is None:
        batches = training if fitting else held_out
      else:
        batches = stream.batches(epoch, fitting, collate)
      total, correct, tokens, group, rows = 0.0, 0, 0, 0, 0
      for step, batch in enumerate(batches, start=1):
        ids, mask, *labels = batch
        rows += len(ids)
        inputs.append((fitting, *(v.cpu() for v in batch)))
        with torch.set_grad_enabled(fitting):
          with torch.autocast(device, dtype=torch.bfloat16, enabled=bf16):
            logits = model(input_ids=ids, attention_mask=mask)
          unshifted = labels[0] if labels else ids
          targets = unshifted[:, 1:].masked_fill(~mask[:, 1:], -100)
          scores = logits[:, :-1].float().flatten(0, 1)
          if labels:
            inputs[-1] += (scores.detach().cpu(), targets.flatten().cpu())
          loss = functional.cross_entropy(scores, targets.flatten(), reduction="sum")
          total += loss.item()
          correct += int((scores.argmax(-1) == targets.flatten()).sum())
          count = int((targets != -100).sum())
          tokens += count
          if fitting:
            loss.backward()
            group += count
            if step % 2 == 0 or step == len(batches):
              for p in model.parameters():
                p.grad.div_(group)
              nn.utils.clip_grad_norm_(model.parameters(), 0.25, error_if_nonfinite=True)
              optimizer.step()
              updates.append(snapshot(optimizer))
              optimizer.zero_grad(set_to_none=True)
              group = 0
              if step != len(batches):
                save(epoch - 1, version=2, partial=dict(updates=step // 2, batches=step,
                  rows=rows, tokens=tokens, correct=correct, loss_sum=total))
      report = dict(batches=len(batches), rows=len(batches.dataset), tokens=tokens,
        correct=correct, loss=total / tokens, accuracy=correct / tokens,
        updates=(len(batches) + 1) // 2 if fitting else 0)
      if fitting:
        last = report
      else:
        lines.append(f"epoch {epoch}  loss {total/tokens:.6f}  correct {correct}/{tokens}")
        if epoch:
          save(epoch, version=1, training=last, validation=report)
  return lines, inputs, updates, checkpoints, offsets


def snapshot(optimizer):
  params = optimizer.param_groups[0]["params"]
  return ([p.grad.detach().clone() for p in params], [p.detach().clone() for p in params],
    deepcopy(optimizer.state_dict()))


def trace(options, train, valid, stream):
  actual_inputs, actual_updates, published = [], [], []
  iterate = DataLoader.__iter__
  embed = nn.Embedding.forward
  cross_entropy = functional.cross_entropy
  modes, starts, parameters = [], [], []
  step = torch.optim.AdamW.step
  save = torch.save

  def capture(loader):
    if stream is not None:
      starts.append(loader.dataset.start)
      assert type(loader.dataset) is range and loader.num_workers == 0
      assert isinstance(loader.sampler, torch.utils.data.SequentialSampler)
    for batch in iterate(loader):
      actual_inputs.append(tuple(batch[k].cpu() for k in ("input_ids", "attention_mask", "labels") if k in batch))
      yield batch

  def loss(scores, targets, *args, **kwargs):
    if actual_inputs and len(actual_inputs[-1]) == 3:
      actual_inputs[-1] += (scores.detach().cpu(), targets.cpu())
    return cross_entropy(scores, targets, *args, **kwargs)

  def record(layer, ids):
    modes.append(layer.training)
    return embed(layer, ids)

  def after(optimizer, *a, **kw):
    assert flags() == (True, False)
    value = step(optimizer, *a, **kw)
    parameters[:] = optimizer.param_groups[0]["params"]
    actual_updates.append(snapshot(optimizer))
    return value

  def publish(state, file):
    assert parameters and all(p.grad is None for p in parameters)
    published.append(deepcopy(state))
    save(state, file)

  with patch.object(nn.Embedding, "forward", record), patch.object(torch.optim.AdamW, "step", after):
    with patch.object(torch, "save", publish), patch.object(DataLoader, "__iter__", capture):
      with patch.object(functional, "cross_entropy", loss):
        report = run(options, train, valid)
  actual = [(mode, *batch) for mode, batch in zip(modes, actual_inputs, strict=True)]
  return report, actual, actual_updates, published, starts


def compare(folder, train, valid, bf16, stream=None, cross=True, compact=False, replay=False, tied=False):
  precision = "bf16" if bf16 else "fp32"
  torch.use_deterministic_algorithms(True)
  lines, inputs, updates, checkpoints, offsets = reference(train, valid, bf16, stream, compact, tied)
  assert len(updates) == 6 and len(lines) == 3
  torch.use_deterministic_algorithms(True, warn_only=True)
  target = folder / "trained.pt"
  options = dict(GOO_SAVE_STATE=str(target), GOO_PRECISION=precision)
  if compact:
    options["GOO_COMPACT_ATTENTION"] = "1"
  if tied:
    options["GOO_TIE_EMBEDDINGS"] = "1"
  if replay:
    # Keep the oracle on the ordinary path and compare every gradient.
    options["GOO_CHECKPOINT_BLOCKS"] = "1"
  if stream is not None:
    options.update(stream.options)
  report, actual, actual_updates, published, starts = trace(options, train, valid, stream)
  assert report == lines, (report, lines)
  exact(actual, inputs)
  assert starts == ([0] * 5 if stream is not None else [])
  epochs = [state for state in checkpoints if state["version"] == 1]
  exact(actual_updates, updates)
  for produced, expected in zip(published, epochs, strict=True):
    exact({key: produced[key] for key in expected}, expected)
  baseline = load(target)
  exact(baseline, published[-1])
  assert baseline["settings"]["config"].get("compact_attention") is (True if compact else None)
  assert baseline["settings"].get("checkpoint_blocks") is (True if replay else None)
  assert baseline["settings"]["config"].get("tie_embeddings") is (True if tied else None)
  weights = baseline["model"]
  assert (weights["head.weight"].data_ptr() == weights["tokens.weight"].data_ptr()) == tied
  assert len(baseline["optimizer"]["state"]) == len(weights) - int(tied)
  assert target.stat().st_mode & 0o777 == 0o600
  if stream is not None:
    stream.verify(baseline)
  else:
    assert "stream" not in baseline["settings"]

  path = folder / "restart.pt"
  settings = dict(options, GOO_SAVE_STATE=str(path))
  moved = folder / "copy.raw"
  if stream is None:
    moved.write_bytes(train.read_bytes())
  else:
    stream.relocate(moved)
  for first, last in [(False, True), (True, False)] if cross and executable.is_file() else [(False, False)]:
    report = run(dict(settings, GOO_EPOCHS="1"), train, valid, first)
    assert report == lines[:2]
    exact(load(path), published[0])
    resumed = dict(settings, GOO_RESUME=str(path))
    assert run(resumed, moved, valid, last) == ["resuming after epoch 1", lines[-1]]
    exact(load(path), baseline)
    original = path.read_bytes()
    assert run(resumed, train, valid) == ["resuming after epoch 2"]
    assert original == path.read_bytes()
  mode = "random" if stream is None else stream.description
  if compact:
    mode += " compact"
  if replay:
    mode += " replay"
  if tied:
    mode += " tied"
  print(device, precision, mode, len(inputs), "batches, 6 updates and all restart fields matched")
  if stream is not None and (len(stream.train) > 1 or "pairs" in baseline["settings"]):
    for state in checkpoints:
      state.update(format=baseline["format"], settings=baseline["settings"])
    expected = lines, inputs, updates, checkpoints, offsets
    check_updates(folder, options, expected, cross and executable.is_file(), command,
      partial(run, train=train, valid=valid),
      partial(trace, train=train, valid=valid, stream=stream))


def failures(folder, train, valid):
  target = folder / "protected.pt"
  first = dict(GOO_SAVE_STATE=str(target), GOO_EPOCHS="1")
  run(first, train, valid)
  original = target.read_bytes()
  resume = dict(GOO_RESUME=str(target), GOO_SAVE_STATE=str(target))
  changed = "checkpoint settings or input contents changed"
  for option, value in [
    ("GOO_COMPACT_ATTENTION", "1"), ("GOO_LOSS_CHUNK_SIZE", "4"), ("GOO_TIE_EMBEDDINGS", "1"),
    ("GOO_HEADS", "4"), ("GOO_KV_HEADS", "1"), ("GOO_BATCH_SIZE", "4"), ("GOO_ACCUMULATE", "4"),
    ("GOO_LEARNING_RATE", "0.002"), ("GOO_MAX_GRAD_NORM", "0"), ("GOO_SEED", "2"),
    ("GOO_PRECISION", "bf16"), ("GOO_DETERMINISTIC", "0"), ("GOO_CONTEXT", "10"),
  ]:
    run({**resume, option: value}, train, valid, error=changed)
  for file in train, valid:
    old, contents = file.stat(), file.read_bytes()
    file.write_bytes(contents[:-1] + bytes([contents[-1] ^ 1]))
    os.utime(file, ns=(old.st_atime_ns, old.st_mtime_ns))
    run(resume, train, valid, error=changed)
    file.write_bytes(contents)
  for option, value in [
    ("GOO_TIE_EMBEDDINGS", "true"), ("GOO_COMPACT_ATTENTION", "true"), ("GOO_KV_HEADS", "-1"), ("GOO_KV_HEADS", "32769"),
    ("GOO_DEVICE", "cuda:0"), ("GOO_PRECISION", "fp16"), ("GOO_DETERMINISTIC", "yes"),
    ("GOO_CONTEXT", "0"), ("GOO_BATCH_SIZE", "-2"), ("GOO_SEED", "9" * 5000),
    ("GOO_EPOCHS", "0"), ("GOO_ACCUMULATE", "1.2"), ("GOO_LAYERS", "257"),
    ("GOO_LEARNING_RATE", "bad"), ("GOO_LEARNING_RATE", "0"), ("GOO_MAX_GRAD_NORM", "-1"),
    ("GOO_LEARNING_RATE", "nan"), ("GOO_MAX_GRAD_NORM", "inf"),
  ]:
    run({**first, option: value}, train, valid, error=option)
  run(dict(first, GOO_WIDTH="14"), train, valid, error="even number")
  run(dict(first, GOO_HEADS="4", GOO_KV_HEADS="3"), train, valid, error="positive divisor")
  run(dict(first, GOO_KV_HEADS="4"), train, valid, error="positive divisor")
  assert run(dict(resume, GOO_KV_HEADS="2", GOO_EPOCHS="1"), train, valid) == ["resuming after epoch 1"]
  assert target.read_bytes() == original
  run(first, train, train, error="separate training and validation")
  alias = folder / "link"
  alias.hardlink_to(train)
  run(first, train, alias, error="separate training and validation")
  link = folder / "sym"
  link.symlink_to(valid)
  for path in alias, link, train, valid:
    for key in "GOO_RESUME", "GOO_SAVE_STATE":
      run({key: str(path)}, train, valid, error="separate from both inputs")
  empty = folder / "empty"
  run(dict(first, GOO_RESUME=str(empty)), train, valid, error="GOO_RESUME")
  run(dict(first, GOO_SAVE_STATE=str(folder)), train, valid, error="GOO_SAVE_STATE")
  for data in b"", b"x":
    empty.write_bytes(data)
    run(first, empty, valid, error="at least two bytes")
    run(first, train, empty, error="at least two bytes")

  bad = folder / "bad.pt"
  damaged = dict(resume, GOO_RESUME=str(bad))
  invalid = "invalid checkpoint progress"
  for name in ("training", "validation"):
    report = load(target)[name]
    for key in ("batches", "rows", "tokens", "correct", "loss", "accuracy", "updates"):
      state = load(target)
      del state[name][key]
      torch.save(state, bad)
      run(damaged, train, valid, error=invalid)
      if executable.is_file() and name == "validation" and key == "loss":
        run(damaged, train, valid, native=True, error=invalid)
    state = load(target)
    state[name] = OrderedDict(report)
    torch.save(state, bad)
    run(damaged, train, valid, error=invalid)
  validation = load(target)["validation"]
  for keys, value, message in [
    (("format",), "other", "version 1"),
    (("version",), True, "version 1"),
    (("epoch",), True, "progress"),
    (("updates",), 7, "progress"),
    (("training", "tokens"), 1, invalid),
    (("training", "correct"), -1, invalid),
    (("training", "loss"), 1, invalid),
    (("training", "loss"), -0.5, invalid),
    (("training", "loss"), float("inf"), invalid),
    (("validation", "loss"), float("nan"), invalid),
    (("validation", "tokens"), str(validation["tokens"]), invalid),
    (("validation", "rows"), float(validation["rows"]), invalid),
    (("validation", "correct"), validation["tokens"] + 1, invalid),
    (("validation", "accuracy"), 2.0, invalid),
    (("validation", "updates"), False, invalid),
    (("settings", "deterministic"), 1, changed),
    (("cpu_rng",), torch.zeros(3, dtype=torch.uint8), "random state"),
    (("model", "tokens.weight"), torch.zeros(3), "weights"),
    (("model", "norm.weight"), torch.full((16,), float("nan")), "weights"),
    (("optimizer", "state", 0, "step"), torch.tensor(2.0), "optimizer"),
    (("optimizer", "state", 0, "exp_avg"), None, "optimizer"),
    (("optimizer", "state", 0, "exp_avg_sq"), torch.full((256, 16), -1.0), "optimizer"),
    (("optimizer", "param_groups", 0, "lr"), 1e-6, "optimizer"),
  ]:
    state = load(target)
    parent = state
    for name in keys[:-1]:
      parent = parent[name]
    parent[keys[-1]] = value
    torch.save(state, bad)
    run(damaged, train, valid, error=message)
    if executable.is_file() and keys == ("validation", "updates"):
      run(damaged, train, valid, native=True, error=message)
  assert target.read_bytes() == original

  files = set(folder.iterdir())
  fault = OSError("interrupted")

  def partial_save(state, path):
    assert path.parent.parent == folder and path != target
    assert state["epoch"] == 2
    path.write_bytes(b"partial")
    raise fault

  for owner, name, fail in [
    (torch, "save", dict(side_effect=partial_save)),
    (torch.optim.AdamW, "step", dict(side_effect=fault)),
  ]:
    with patch.object(owner, name, **fail):
      try:
        run(resume, train, valid)
      except OSError as error:
        assert error is fault
      else:
        raise AssertionError(name)
    assert target.read_bytes() == original and set(folder.iterdir()) == files
  run(resume, train, valid)
  run(dict(first, GOO_RESUME=str(target)), train, valid, error="precedes the saved epoch")
  assert load(target)["epoch"] == 2
  one = folder / "one.pt"
  tiny = dict(GOO_EPOCHS="1", GOO_CONTEXT="1", GOO_ACCUMULATE="99",
    GOO_SAVE_STATE=str(one), GOO_MAX_GRAD_NORM="0", GOO_DETERMINISTIC="0")
  empty.write_bytes(b"\x00\xff")
  run(tiny, empty, valid)
  state = load(one)
  assert state["training"]["tokens"] == state["updates"] == 1
  assert state["validation"]["tokens"] == len(valid.read_bytes()) - 1
  print("checkpoint validation, aliases, option checks and interrupted saves passed")


def main(folder):
  train, valid = folder / "train.raw", folder / "valid.raw"
  # Include all byte ranges, partial batches and an odd number of batches.
  train.write_bytes(bytes((i * 73 + 11) % 256 for i in range(125)))
  valid.write_bytes(bytes((i * 19 + 23) % 256 for i in range(38)))
  compare(folder, train, valid, False)
  compare(folder, train, valid, False, replay=True)
  check_command(command, folder, device, executable.is_file())
  if not args.cuda:
    broken_sharing(command, folder, train, valid, False)
  compare(folder, train, valid, False, tied=True)
  if not args.cuda:
    broken_sharing(command, folder, train, valid, True)
  if not args.cuda or torch.cuda.is_bf16_supported():
    compare(folder, train, valid, True)
    compare(folder, train, valid, True, cross=False, replay=True)
    compare(folder, train, valid, True, compact=True, replay=True, tied=True)
  if not args.cuda:
    failures(folder, train, valid)
  check_streams(folder, run, compare, device, executable.is_file())


with TemporaryDirectory(dir=root) as folder:
  if args.pairs:
    check_pairs(Path(folder), command, compare, device, executable.is_file(), rotary_lm)
  elif args.tokenizer:
    check_tokenizer(Path(folder), command, compare, device, executable.is_file())
    check_text(Path(folder), command, rotary_lm, device, executable.is_file())
    check_text_pairs(Path(folder) / "pairs", command, compare, device, executable.is_file())
  elif args.directories:
    check_directories(Path(folder), partial(command, defaults=False), rotary_lm, device, executable.is_file())
  elif args.adapters:
    check_adapters(Path(folder), partial(command, defaults=False), rotary_lm, device, executable.is_file())
  elif args.initial:
    check_initial(Path(folder), partial(command, defaults=False), rotary_lm, device, executable.is_file())
  elif args.packed:
    check_packed(Path(folder), run, command, compare, device, executable.is_file())
  else:
    main(Path(folder))
