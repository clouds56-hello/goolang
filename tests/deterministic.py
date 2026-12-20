"""Exercise opt-in algorithm scope and cross-host CPU checkpoint behavior."""

from contextlib import redirect_stdout
from io import StringIO
import os
from pathlib import Path
import runpy
import subprocess
import sys
from unittest.mock import patch

import torch
from torch.nn import functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from transformer_reference import exact

module = Path(sys.argv[1]).resolve()
root = module.parent
native = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
clean = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
clean.update(CUDA_VISIBLE_DEVICES="", GOO_DEVICE="cpu")
torch.set_num_threads(1)


def flags():
  return (torch.are_deterministic_algorithms_enabled(),
    torch.is_deterministic_algorithms_warn_only_enabled())


def load(path):
  return torch.load(path, map_location="cpu", weights_only=True)


def run(options, program=None, args=(), error=None):
  env = {**clean, **options}
  if program:
    result = subprocess.run([program, *args], env=env, capture_output=True, text=True)
    output = result.stdout + result.stderr
    assert bool(result.returncode) == bool(error), output
    if error:
      assert error in output, output
    return output

  before = flags()
  out = StringIO()
  try:
    with patch.dict(os.environ, env, clear=True), redirect_stdout(out):
      with patch.object(sys, "argv", [str(module), *args]):
        runpy.run_path(str(module), run_name="__main__")
  except (AssertionError, RuntimeError, ValueError):
    if not error:
      raise
    assert error in out.getvalue(), (error, out.getvalue())
  else:
    assert not error, error
  finally:
    assert flags() == before
  return out.getvalue()


def restart():
  saved = root / "saved.pt"
  expected = root / "all.pt"
  settings = dict(GOO_ATTENTION="sdpa", GOO_DETERMINISTIC="1", GOO_SEED="42",
    GOO_LOSS_LAYOUT="flat", GOO_SAVE_STATE=str(saved))
  run(dict(settings, GOO_STEPS="5", GOO_SAVE_STATE=str(expected)))
  for start, finish in [(None, native), (native, None)] if native else [(None, None)]:
    run(dict(settings, GOO_STEPS="2"), start)
    record = load(saved)
    assert record["settings"]["deterministic"] is True
    assert "cublas_workspace" not in record["settings"]
    assert record["step"] == 2
    continued = dict(settings, GOO_RESUME=str(saved), GOO_STEPS="3")
    report = run(continued, finish)
    assert "resuming training from step 2" in report and "saved training state at step 5" in report
    exact(load(expected), load(saved))

  def preserved(options, reason):
    original = saved.read_bytes()
    run(options, error=reason)
    assert saved.read_bytes() == original

  preserved(dict(continued, GOO_DETERMINISTIC="0"), "settings or corpus")
  preserved(dict(continued, GOO_DETERMINISTIC="yes"), "GOO_DETERMINISTIC")
  preserved(dict(continued, GOO_LOSS_LAYOUT="sequence"), "settings or corpus")
  broken = load(saved)
  broken["settings"]["deterministic"] = 1
  torch.save(broken, saved)
  preserved(continued, "determinism")
  # An explicit CUDA sequence layout fails before opening a CUDA context.
  preserved(dict(continued, GOO_DEVICE="cuda", GOO_LOSS_LAYOUT="sequence"), "GOO_LOSS_LAYOUT=flat")
  ordinary = dict(GOO_STEPS="5", GOO_ATTENTION="sdpa", GOO_LOSS_LAYOUT="flat",
    GOO_SAVE_STATE=str(saved))
  run(ordinary)
  base = load(saved)
  assert "deterministic" not in base["settings"] and "cublas_workspace" not in base["settings"]
  preserved(continued, "settings or corpus")
  run(dict(ordinary, GOO_DETERMINISTIC="0"))
  exact(base, load(saved))
  print("CPU 2 + 3 strict SDPA restart, default compatibility and protected checkpoints passed")


def lifetime():
  events = []
  original_loss = functional.cross_entropy
  original_save = torch.save

  def loss(*args, **kwargs):
    events.append(flags())
    return original_loss(*args, **kwargs)

  def save(data, *args, **kwargs):
    events.append(flags())
    if "settings" in data:
      assert data["settings"]["deterministic"] is True
    return original_save(data, *args, **kwargs)

  held_out = root / "validation.txt"
  held_out.write_text("a separate document for validation\n" * 2, encoding="utf-8")
  best = root / "best.pt"
  options = dict(GOO_DETERMINISTIC="1", GOO_STEPS="3", GOO_SAVE_EVERY="2",
    GOO_SAVE_STATE=str(root / "strict.pt"), GOO_EVAL_EVERY="2",
    GOO_EVAL_CORPUS=str(held_out), GOO_BEST_STATE=str(best))
  failure = RuntimeError("injected loss failure")
  for enabled, warnings in [(False, False), (True, True), (True, False), (False, True)]:
    torch.use_deterministic_algorithms(enabled, warn_only=warnings)
    with patch.object(functional, "cross_entropy", loss), patch.object(torch, "save", save):
      events.clear()
      run(options)
      assert events and set(events) == {(True, False)}
      assert load(best)["settings"]["deterministic"] is True
    with patch.object(functional, "cross_entropy", side_effect=failure):
      try:
        run(options)
      except RuntimeError as error:
        assert error is failure
      else:
        raise AssertionError("suppressed a PyTorch exception")
    with patch.object(functional, "cross_entropy", loss):
      events.clear()
      run(dict(GOO_DETERMINISTIC="0", GOO_STEPS="1"))
      assert events and set(events) == {flags()}
  print("strict training, best and periodic snapshots restored both flags on success and failure")


def library_and_fine_tune():
  from importlib.util import module_from_spec, spec_from_file_location

  def imported(path):
    spec = spec_from_file_location("byte_lm", path)
    api = module_from_spec(spec)
    spec.loader.exec_module(api)
    return api

  torch.use_deterministic_algorithms(False)
  options = dict(GOO_DETERMINISTIC="1", GOO_LOSS_LAYOUT="flat")
  base = root / "base.pt"
  data = root / "records.jsonl"
  output = root / "tuned.pt"
  data.write_text('{"prompt":"abc","completion":"def"}\n' * 3, encoding="utf-8")
  paths = [module, root / "ext/byte_lm.so"] if native else [module]
  for path in paths:
    with patch.dict(os.environ, options):
      with patch.object(torch, "use_deterministic_algorithms", side_effect=AssertionError):
        api = imported(path)
        model = api.create_model()
        optimizer = torch.optim.AdamW(model.parameters())
        ids = torch.arange(17)[None]
        api.train_adamw(model, optimizer, ids[:, :-1], ids[:, 1:])
        api.save_model(model, str(base))
        assert flags() == (False, False)

  torch.use_deterministic_algorithms(True, warn_only=True)
  args = ["fine_tune", str(base), str(data), str(output)]
  events = []
  original = functional.cross_entropy

  def record(*args, **kwargs):
    events.append(flags())
    return original(*args, **kwargs)

  with patch.object(functional, "cross_entropy", record):
    report = run(options, args=args)
  assert events and set(events) == {(True, False)}
  tuned = load(output)
  assert "deterministic" not in tuned
  if native:
    assert run(options, native, args=args) == report
    exact(tuned, load(output))
  original_bytes = output.read_bytes()
  run(dict(options, GOO_DETERMINISTIC="-1"), args=args, error="GOO_DETERMINISTIC")
  assert output.read_bytes() == original_bytes
  print("strict fine-tune and unaffected library imports, updates and weights passed")


restart()
lifetime()
library_and_fine_tune()
