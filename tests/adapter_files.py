"""Check compact transfers against direct merged training on both Python hosts."""

from copy import deepcopy
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from unittest.mock import patch

import torch
from torch.nn import functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from fine_tune import api, batch, clean, module, native, pairs, read, root, run, settings, vocab
from kernels import load
from transformer_reference import exact

apis = [api]
if native:
  apis.append(load("byte_lm", root / "ext" / "byte_lm.so"))
compact = dict(GOO_LORA_OUTPUT="adapter", GOO_LORA_RANK="4")


def command(program, folder, *args, error=None, **env):
  prefix = [program] if program else [sys.executable, module]
  call = subprocess.run([*prefix, *args], cwd=folder, env={**clean, **env},
    capture_output=True, text=True)
  if error:
    assert call.returncode and error in call.stdout + call.stderr, call
  else:
    assert call.returncode == 0, call.stdout + call.stderr
  return call.stdout


def check_file(path, base, trained, layers, rank, scale):
  data = read(path)
  assert set(data) == {"format", "version", "base_sha256", "rank", "scale", "factors"}
  assert data["format"] == "goo.byte_lm.adapter" and data["version"] == 1
  assert data["base_sha256"] == hashlib.sha256(base.read_bytes()).hexdigest()
  assert data["rank"] == rank and data["scale"] == scale
  factors = data["factors"]
  assert len(factors) == layers * 4
  seen = set()
  expected = api.load_model(str(base))
  with torch.no_grad():
    for i in range(layers):
      layer = expected["layer"] if layers == 1 else expected["layers"][i]
      for j, linear in enumerate((layer.linear1, layer.linear2), start=1):
        prefix = f"{i}.linear{j}"
        down, up = [factors[f"{prefix}.{key}"] for key in ("down", "up")]
        assert down.shape == (rank, linear.in_features)
        assert up.shape == (linear.out_features, rank)
        for t in (down, up):
          assert type(t) is torch.Tensor and t.dtype == torch.float32
          assert t.is_contiguous() and not t.requires_grad and t.isfinite().all()
          assert t.untyped_storage().nbytes() == t.numel() * 4
          assert t.data_ptr() not in seen
          seen.add(t.data_ptr())
        linear.weight.add_((up @ down) * scale)
  exact(dict(expected.state_dict()), trained["weights"])


def cross_host(folder, stacked):
  base, train, valid, merged, adapter, result = [
    folder / name for name in ("base.pt", "train", "valid", "merged.pt", "adapter.pt", "result.pt")
  ]
  kernel = stacked and native is not None
  if stacked:
    torch.manual_seed(513)
    options = dict(layers=4, heads=4, width=128, ff_width=256, vocab_size=258, tie_embeddings=True)
    model = api.create_kernel_transformer("cpu", sys.modules["train_ops"], options) if kernel else (
      api.create_transformer(options=options))
    api.save_model(model, str(base), vocab=vocab)
  else:
    command(None, folder, GOO_STEPS="4", GOO_LAYERS="2", GOO_SAVE_STATE=str(base))
  original = base.read_bytes()
  train.write_text("".join(json.dumps(dict(q=p, a=c)) + "\n" for p, c in pairs))
  valid.write_text('{"q":"z=","a":"z"}\n')
  options = {**settings, "GOO_LORA_RANK": "3" if stacked else "4"}
  if stacked:
    options.update(GOO_LORA_ALPHA="7.5", GOO_EVAL_RECORDS=str(valid),
      GOO_SELECT_EPOCH="best", GOO_PRECISION="bf16")
  direct = run([base, train, merged], options)
  weights = read(merged)
  expected = api.load_model(str(merged))
  probe, _ = batch(pairs[:3], stacked)
  args = [base, train, adapter]
  with torch.no_grad():
    expected_logits = api.logits(expected, probe)
  for program in [None, native] if native else [None]:
    log = run(args, {**options, "GOO_LORA_OUTPUT": "adapter"}, program)
    assert log == direct and (not stacked or "selected epoch" in log)
    assert adapter.stat().st_mode & 0o777 == 0o600
    assert adapter.stat().st_size < merged.stat().st_size
    check_file(adapter, base, weights, 4 if stacked else 2,
      3 if stacked else 4, 2.5 if stacked else 1.0)
    saved = adapter.read_bytes()
    moved = folder / "copied.pt"
    moved.write_bytes(original)
    for client in apis:
      before = torch.get_rng_state()
      with torch.autocast("cpu", dtype=torch.bfloat16):
        model = client.load_adapted_model(str(moved), str(adapter), device="cpu")
      assert torch.equal(before, torch.get_rng_state())
      assert not any(m.training or m._forward_hooks for m in model.modules())
      assert all(p.requires_grad and p.grad is None for p in model.parameters())
      assert (model["tokens"].weight is model["head"].weight) == stacked
      assert client.bpe_vocabulary(model) == (vocab if stacked else b"")
      exact(model.state_dict(), expected.state_dict())
      with torch.no_grad():
        exact(client.logits(model, probe), expected_logits)
      exact(client.generate_bytes(model, b"ab", 3), api.generate_bytes(expected, b"ab", 3))
    command(None if program else native, folder, "merge_adapter", moved, adapter, result)
    assert result.stat().st_mode & 0o777 == 0o600
    exact(read(result), weights)
    assert base.read_bytes() == moved.read_bytes() == original and adapter.read_bytes() == saved
    moved.unlink()
  print("layers", 4 if stacked else 2, "base, merged and adapter bytes",
    *[p.stat().st_size for p in (base, merged, adapter)], "predictions matched")
  adapter.unlink()
  base.unlink()
  exact(api.load_model(str(result)).state_dict(), expected.state_dict())


def fail(call, reason):
  try:
    call()
  except ValueError as exc:
    assert reason in str(exc), exc
    return
  raise AssertionError("accepted a broken adapter")


def malformed(folder):
  base, train, adapter, broken, output = [
    folder / name for name in ("base.pt", "train", "adapter.pt", "broken", "result.pt")
  ]
  args = [base, train, adapter]
  config = dict(width=8, ff_width=5, heads=2)
  api.save_model(api.create_transformer(options=config), str(base))
  run(args, {**settings, **compact})
  data = read(adapter)
  output.write_bytes(b"unchanged")
  wrong = folder / "wrong.pt"
  api.save_model(api.create_transformer(options=config), str(wrong))
  for client in apis:
    fail(lambda: client.load_adapted_model(str(wrong), str(adapter)), "original base")
    fail(lambda: client.load_adapted_model(str(base), str(base)), "distinct")
  for program in [None, native] if native else [None]:
    command(program, folder, "merge_adapter", wrong, adapter, output, error="original base")
    for source in [base, adapter]:
      alias = folder / "alias"
      alias.hardlink_to(source)
      command(program, folder, "merge_adapter", base, adapter, alias, error="distinct")
      assert alias.samefile(source)
      alias.unlink()
    assert output.read_bytes() == b"unchanged"
  original = base.read_bytes(), adapter.read_bytes()
  for options, reason in [
    (dict(GOO_LORA_OUTPUT="small"), "GOO_LORA_OUTPUT"),
    (dict(GOO_LORA_OUTPUT="adapter"), "positive GOO_LORA_RANK"),
    ({**compact, "GOO_LORA_RANK": "6"}, "cannot exceed 5"),
  ]:
    run(args, {**settings, **options}, error=reason)
    assert (base.read_bytes(), adapter.read_bytes()) == original

  def reject(item, reason):
    torch.save(item, broken)
    for client in apis:
      fail(lambda: client.load_adapted_model(str(base), str(broken)), reason)

  reject([], "fields")
  reject({**data, "other": []}, "fields")
  for key, values, reason in [
    ("format", [None, "other"], "format"),
    ("version", [True, 1.0, 3], "version"),
    ("base_sha256", [123, ""], "original base"),
    ("rank", [False, 0, -1, 6, 4.0], "rank"),
    ("scale", [True, 1, 0., -1., float("nan"), float("inf")], "scale"),
    ("factors", [[], {}], "count"),
  ]:
    for value in values:
      reject({**data, key: value}, reason)
  factors = data["factors"]
  key = "0.linear1.down"
  t = factors[key]
  for bad in [0, None, t[:1].clone(), t.t().contiguous().t(), t.half(), t.double(),
    t.clone().requires_grad_(), t.clone().fill_(float("nan")), t.clone().fill_(float("inf")),
    torch.cat([t, t])[:len(t)], t.to_sparse(), t.to("meta")]:
    reject({**data, "factors": {**factors, key: bad}}, "factor")
  alias = t.view_as(factors["0.linear2.up"])
  reject({**data, "factors": {**factors, "0.linear2.up": alias}}, "factor")
  overflow = deepcopy(data)
  overflow["scale"] = 1e100
  reject(overflow, "nonfinite parameter")
  for client in apis:
    loaded = client.load_adapted_model(str(base), str(adapter))
    assert loaded["layer"].linear1.weight.shape == (5, 8)
  assert (base.read_bytes(), adapter.read_bytes()) == original
  print("wrong base, aliases, options, malformed headers, factors and overflow rejected")


def late_failures(folder):
  base, train, valid, output = [folder / name for name in ("base.pt", "train", "valid", "adapter.pt")]
  args = [base, train, output]
  original = base.read_bytes()
  run(args, {**settings, **compact, "GOO_EPOCHS": "1"})
  first = read(output)
  options = {**settings, **compact, "GOO_SELECT_EPOCH": "best", "GOO_EVAL_RECORDS": str(valid)}
  loss = functional.cross_entropy
  save = torch.save
  files = set(folder.iterdir())

  def choose(losses, error=None):
    values = iter(losses)

    def rank(*args, **kwargs):
      actual = loss(*args, **kwargs)
      if kwargs.get("reduction") == "none":
        return torch.full_like(actual, next(values), dtype=torch.float64)
      return actual

    with patch.object(functional, "cross_entropy", rank):
      return run(args, options, error=error)

  assert choose([1., 2., 1.]).splitlines()[-1] == "selected epoch 1"
  exact(first, read(output))
  output.write_bytes(b"previous")

  def preserved():
    assert output.read_bytes() == b"previous" and base.read_bytes() == original
    assert files == set(folder.iterdir())

  def swap():
    temp = folder / "replacement.pt"
    temp.write_bytes(original)
    temp.replace(base)

  def change_base(*args, **kwargs):
    save(*args, **kwargs)
    swap()

  with patch.object(torch, "save", change_base):
    choose([1., 2., 3.], "adapter base changed")
  preserved()
  attempts = 0

  def fail_save(*args, **kwargs):
    nonlocal attempts
    attempts += 1
    save(*args, **kwargs)
    if attempts == 2:
      raise OSError("interrupted save")

  with patch.object(torch, "save", fail_save):
    try:
      choose([2., 1., 3.])
    except OSError as e:
      assert str(e) == "interrupted save"
    else:
      raise AssertionError("lost a save error")
  preserved()

  # A replacement during the base load also invalidates the operation.
  read_original = torch.load
  save(first, output)

  def change_source(path, *args, **kwargs):
    loaded = read_original(path, *args, **kwargs)
    if Path(path) == base:
      swap()
    return loaded

  with patch.object(torch, "load", change_source):
    for client in apis:
      fail(lambda: client.load_adapted_model(str(base), str(output)), "adapter base changed")
  exact(first, read(output))
  print("earliest adapter, base replacement and failed staged saves passed")


with tempfile.TemporaryDirectory(dir=root) as directory:
  folder = Path(directory)
  cross_host(folder, False)
  cross_host(folder, True)
  malformed(folder)
  late_failures(folder)
