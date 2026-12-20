"""Stop at optimizer boundaries and compare every remaining batch and state."""

from copy import deepcopy
from unittest.mock import patch

import torch

from rotary_reference import Reference
from rotary_sampling import sample
from transformer_reference import exact


def load(path):
  return torch.load(path, weights_only=True)


def check_updates(folder, options, expected, native, command, run, trace):
  lines, inputs, updates, checkpoints, offsets = expected
  target = folder / "periodic.pt"
  base = dict(options, GOO_SAVE_STATE=str(target), GOO_SAVE_EVERY="1")
  report, batches, steps, published, starts = trace(base)
  exact((report, batches, steps, published), (lines, inputs, updates, checkpoints))
  exact(starts, [0] * 5)
  assert [s["version"] for s in published] == [2, 2, 1, 2, 2, 1]
  resume = dict(base, GOO_RESUME=str(target))

  # Resume after every nonfinal step, including both sides of validation.
  for step, state in enumerate(published[:-1], start=1):
    torch.save(state, target)
    report, batches, steps, saved, starts = trace(resume)
    first = state.get("partial", {}).get("rows", 0)
    assert starts[0] == first and not any(starts[1:]), starts
    exact(report[1:], lines[state["epoch"] + 1:])
    exact(batches, inputs[offsets[step - 1]:])
    exact(steps, updates[step:])
    exact(saved, checkpoints[step:])
    exact(load(target), checkpoints[-1])

  # With accumulation of two batches and a three-batch shuffle group,
  # step one stops inside the first group and step two inside the next.
  config = dict(base, GOO_SAVE_EVERY="2", GOO_MAX_UPDATES="1")
  report, batches, steps, saved, _ = trace(config)
  assert report == [lines[0], "stopped after update 1 in epoch 1"]
  exact((batches, steps, saved), (inputs[:offsets[0]], updates[:1], checkpoints[:1]))
  assert target.stat().st_mode & 0o777 == 0o600
  before = target.read_bytes()
  repeat = dict(config, GOO_RESUME=str(target))
  assert trace(repeat) == (["resuming after update 1 in epoch 1"], [], [], [], [])
  assert target.read_bytes() == before
  report = run(dict(repeat, GOO_MAX_UPDATES="2"), native=native)
  assert report == ["resuming after update 1 in epoch 1", "stopped after update 2 in epoch 1"]
  exact(load(target), checkpoints[1])
  report, batches, steps, saved, starts = trace(dict(repeat, GOO_MAX_UPDATES="5"))
  assert report == ["resuming after update 2 in epoch 1", lines[1], "stopped after update 5 in epoch 2"]
  exact(starts, [12, 0, 0])
  exact(batches, inputs[offsets[1]:offsets[4]])
  exact(steps, updates[2:5])
  exact(saved, checkpoints[2:5])
  exact(load(target), checkpoints[4])
  report = run(dict(resume, GOO_MAX_UPDATES="6"))
  assert report == ["resuming after update 5 in epoch 2", lines[2]]
  exact(load(target), checkpoints[-1])

  report, _, _, saved, _ = trace(dict(config, GOO_MAX_UPDATES="3"))
  assert report == lines[:2]
  exact(saved, [checkpoints[1], checkpoints[2]])
  report, _, _, saved, _ = trace(dict(config, GOO_MAX_UPDATES="99"))
  assert report == lines
  exact(saved, [checkpoints[i - 1] for i in (2, 3, 4, 6)])
  settings = checkpoints[-1]["settings"]
  device = settings["device"]
  if (device == "cpu" and settings["stream"]["sampler"] == "shuffle"
      and not settings["bf16"] and "token_format" not in settings):
    partial_generation(folder, command, native, checkpoints[0])
    failures(folder, target, base, resume, checkpoints, run)
  print(device, options["GOO_PRECISION"], options["GOO_SAMPLER"],
    "all update restarts matched batches, gradients, losses, AdamW and RNG")


def partial_generation(folder, command, native, state):
  model = Reference(**state["settings"]["config"])
  model.load_state_dict(state["model"])
  model.eval()
  prefix = bytes([255, 0, 127])
  tokens = torch.tensor([list(prefix)])
  expected = sample(model, tokens, None, 10, 15, 0.9, 8, 73)
  checkpoint = folder / "step1.pt"
  torch.save(state, checkpoint)
  before = checkpoint.read_bytes()
  prompt, output = folder / "query.bin", folder / "sample.bin"
  prompt.write_bytes(prefix)
  options = dict(GOO_NEW_TOKENS="15", GOO_SEED="73", GOO_TEMPERATURE="0.9", GOO_TOP_K="8")
  for compiled in [False, True] if native else [False]:
    command(options, ["generate", checkpoint, prompt, output], native=compiled)
    assert output.read_bytes() == bytes(expected[0].tolist())
    assert checkpoint.read_bytes() == before


def failures(folder, target, base, resume, checkpoints, run):
  torch.save(checkpoints[4], target)
  previous = target.read_bytes()
  for key, value in [
    ("GOO_MAX_UPDATES", "-1"), ("GOO_SAVE_EVERY", "2.5"),
    ("GOO_MAX_UPDATES", "2147483648"), ("GOO_SAVE_EVERY", "2147483648"),
    ("GOO_MAX_UPDATES", "4"), ("GOO_EPOCHS", "1"),
  ]:
    run({**resume, key: value}, error=key)
  run(dict(base, GOO_SAVE_STATE=""), error="requires GOO_SAVE_STATE")
  for key in "GOO_SAVE_EVERY", "GOO_MAX_UPDATES":
    run({key: "1"}, error="require GOO_SAMPLER")
  run(dict(resume, GOO_SHUFFLE_BATCHES="4"), error="settings")
  other = "0" if "GOO_COMPACT_ATTENTION" in base else "1"
  run(dict(resume, GOO_COMPACT_ATTENTION=other), error="settings")
  assert previous == target.read_bytes()

  bad = folder / "damaged.pt"
  valid = checkpoints[0]
  for keys, value, reason in [
    (("version",), 3, "version 1 or 2"), (("version",), 1, "progress"),
    (("validation",), {}, "progress"), (("training",), None, "progress"),
    (("updates",), 2, "progress"), (("epoch",), -1, "progress"),
    (("partial",), None, "progress"), (("partial", "updates"), 0, "progress"),
    (("partial", "updates"), 3, "progress"), (("partial", "updates"), True, "progress"),
    (("partial", "rows"), 5, "progress"), (("partial", "batches"), 3, "progress"),
    (("partial", "tokens"), valid["partial"]["tokens"] + 1, "progress"),
    (("partial", "correct"), 999, "progress"), (("partial", "loss_sum"), 0, "progress"),
    (("partial", "loss_sum"), float("inf"), "progress"),
    (("partial", "loss_sum"), float("nan"), "progress"),
    (("partial", "loss_sum"), -1.0, "progress"),
    (("optimizer", "state", 0, "step"), torch.tensor(0.0), "optimizer"),
    (("cpu_rng",), torch.ones(2), "random state"),
  ]:
    state = deepcopy(valid)
    parent = state
    for name in keys[:-1]:
      parent = parent[name]
    parent[keys[-1]] = value
    torch.save(state, bad)
    run(dict(resume, GOO_RESUME=str(bad)), error=reason)
    assert previous == target.read_bytes()

  failure = OSError("interrupted")
  step = torch.optim.AdamW.step
  forward = torch.nn.Embedding.forward
  counter = 0

  def interrupt_update(*args, **kw):
    nonlocal counter
    counter += 1
    if counter == 2:
      raise failure
    return step(*args, **kw)

  def interrupt_validation(layer, ids):
    if not layer.training:
      raise failure
    return forward(layer, ids)

  def partial_save(state, path):
    assert state["updates"] == 2
    path.write_bytes(b"unfinished")
    raise failure

  for obj, name, fault, expected in [
    (torch, "save", partial_save, 1),
    (torch.optim.AdamW, "step", interrupt_update, 2),
    (torch.nn.Embedding, "forward", interrupt_validation, 2),
  ]:
    torch.save(valid, target)
    files = set(folder.iterdir())
    with patch.object(obj, name, fault):
      try:
        run(resume)
      except OSError as exc:
        assert exc is failure
      else:
        raise AssertionError(name)
    assert set(folder.iterdir()) == files
    exact(load(target), checkpoints[expected - 1])
    run(resume)
    exact(load(target), checkpoints[-1])
  print("partial generation, invalid progress and interrupted saves, steps and validation passed")
