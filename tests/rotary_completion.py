"""Verify the rotary_train generation command using the actual trained weights."""

from pathlib import Path
from unittest.mock import patch

import torch

from rotary_reference import Reference
from rotary_sampling import sample, states


def check_command(command, folder, device, native):
  checkpoint = folder / "trained.pt"
  prompt = folder / "prompt.bin"
  target = folder / "result.bin"
  data = b"\x00\xff\x80\r\n"
  prompt.write_bytes(data)
  snapshot = checkpoint.read_bytes()
  state = torch.load(checkpoint, map_location="cpu", weights_only=True)
  config = state["settings"]["config"]
  control = Reference(**config).to(device)
  control.load_state_dict(state["model"])
  control.eval()
  ids = torch.tensor([list(data)], device=device)
  args = ["generate", checkpoint, prompt, target]
  for temperature, k, seed, count, cache in [
    (0.0, 0, 42, 12, True), (0.7, 9, 107, 16, True),
    (0.7, 9, 107, 16, False), (1.2, 0, 73, 12, True), (0.0, 1, 73, 0, True),
  ]:
    options = dict(GOO_TEMPERATURE=str(temperature), GOO_TOP_K=str(k),
      GOO_SEED=str(seed), GOO_NEW_TOKENS=str(count), GOO_KV_CACHE=str(int(cache)))
    tokens = sample(control, ids, None, config["max_length"], count, temperature, k, seed)
    expected = bytes(tokens[0].tolist())
    original = states(device)
    assert command(options, args) == []
    assert target.read_bytes() == expected and expected.startswith(data)
    assert target.stat().st_mode & 0o777 == 0o600
    torch.testing.assert_close(states(device), original, atol=0, rtol=0)
    if native and cache and k in (0, 9) and temperature < 1:
      target.write_bytes(b"replace")
      assert command(options, args, native=True) == []
      assert target.read_bytes() == expected
  first = int(sample(control, ids, None, config["max_length"], 1)[0, -1])
  command(dict(GOO_STOP_ID=str(first)), args)
  assert target.read_bytes() == data + bytes([first])
  assert checkpoint.read_bytes() == snapshot and prompt.read_bytes() == data
  print(device, "checkpoint continuations matched with binary prompts and sliding context")
  if device == "cpu":
    failures(command, folder, checkpoint, prompt, target)
  assert checkpoint.read_bytes() == snapshot and prompt.read_bytes() == data


def failures(command, folder, checkpoint, prompt, target):
  args = ["generate", checkpoint, prompt, target]
  original = target.read_bytes()
  for key, value in [
    ("GOO_NEW_TOKENS", "-1"), ("GOO_STOP_ID", "256"), ("GOO_STOP_ID", "-2"),
    ("GOO_TEMPERATURE", "nan"), ("GOO_TEMPERATURE", "-1.5"), ("GOO_TOP_K", "257"),
    ("GOO_KV_CACHE", "2"), ("GOO_DEVICE", "other"), ("GOO_SEED", "9223372036854775808"),
  ]:
    command({key: value}, args, error=key)
  command({}, args[:-1], error="expected generate")
  for index, path in enumerate([checkpoint, prompt]):
    link = folder / f"alias_{index}"
    link.hardlink_to(path)
    command({}, [*args[:-1], link], error="separate")
  command({}, ["generate", checkpoint, checkpoint, target], error="separate")
  bad = folder / "invalid.bin"
  for data in b"", bytes(11):
    bad.write_bytes(data)
    command({}, ["generate", checkpoint, bad, target], error="max_length")
  for keys, value, reason in [
    (("version",), True, "version 1"),
    (("settings",), {}, "configuration"),
    (("settings", "config", "heads"), False, "configuration"),
    (("settings", "config", "kv_heads"), True, "kv_heads"),
    (("settings", "config", "kv_heads"), 0, "kv_heads"),
    (("settings", "config", "kv_heads"), 2, "kv_heads"),
    (("settings", "config", "kv_heads"), 1, "weights"),
    (("settings", "config", "compact_attention"), 1, "Boolean"),
    (("settings", "config", "tie_embeddings"), 1, "tie_embeddings"),
    (("settings", "config", "tie_embeddings"), False, "tie_embeddings"),
    (("settings", "config", "tie_embeddings"), True, "weights"),
    (("settings", "config", "compact_attention"), False, "configuration"),
    (("settings", "config", "unexpected"), True, "configuration"),
    (("settings", "config", "vocab_size"), 255, "configuration"),
    (("settings", "config", "layers"), 500, "configuration"),
    (("settings", "config", "width"), 13, "even number"),
    (("model", "tokens.weight"), torch.zeros((256, 16), dtype=torch.float64), "weights"),
    (("model", "norm.weight"), torch.full((16,), float("inf")), "weights"),
    (("model", "head.weight"), torch.zeros(12), "weights"),
  ]:
    state = torch.load(checkpoint, weights_only=True)
    parent = state
    for name in keys[:-1]:
      parent = parent[name]
    parent[keys[-1]] = value
    torch.save(state, bad)
    command({}, ["generate", bad, prompt, target], error=reason)
  files = set(folder.iterdir())
  write = Path.write_bytes
  failure = OSError("interrupted")

  def partial(path, data):
    assert path.parent.parent == folder
    write(path, data[:2])
    raise failure

  before = states("cpu")
  with patch.object(Path, "write_bytes", partial):
    try:
      command(dict(GOO_NEW_TOKENS="1"), args)
    except OSError as exc:
      assert exc is failure
    else:
      raise AssertionError("missing write error")
  torch.testing.assert_close(states("cpu"), before, atol=0, rtol=0)
  assert set(folder.iterdir()) == files
  assert target.read_bytes() == original
  print("invalid generation settings, checkpoint and failed publication checks passed")


def broken_sharing(command, folder, train, valid, tied):
  source = folder / "trained.pt"
  broken = folder / "broken_weights.pt"
  target = folder / "untouched.bin"
  target.write_bytes(b"previous result")
  resume = dict(GOO_RESUME=str(broken), GOO_SAVE_STATE=str(broken),
    GOO_TIE_EMBEDDINGS=str(int(tied)))
  for defect in (["clone", "stride", "offset"] if tied else ["shared"]):
    state = torch.load(source, weights_only=True)
    resume["GOO_CHECKPOINT_BLOCKS"] = str(int(state["settings"].get("checkpoint_blocks", False)))
    weights = state["model"]
    matrix = weights["head.weight"]
    if defect == "clone":
      weights["tokens.weight"] = matrix.clone()
    elif defect == "stride":
      weights["tokens.weight"] = matrix.view(matrix.size(1), -1).T
    elif defect == "offset":
      flat = torch.cat([matrix.flatten(), matrix.new_zeros(1)])
      weights["tokens.weight"] = flat[:-1].view_as(matrix)
      weights["head.weight"] = flat[1:].view_as(matrix)
    else:
      weights["tokens.weight"] = matrix
    torch.save(state, broken)
    original = broken.read_bytes()
    command(resume, [train, valid], error="invalid checkpoint weights")
    command({}, ["generate", broken, folder / "prompt.bin", target], error="invalid checkpoint weights")
    assert broken.read_bytes() == original and target.read_bytes() == b"previous result"
