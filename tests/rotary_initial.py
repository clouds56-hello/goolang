"""Compare a local Python weight bundle, Goo training and strict weight export."""

from copy import deepcopy
from unittest.mock import patch

import torch
from torch.nn import functional
from torch.nn.utils.rnn import pad_sequence

from rotary_reference import Reference
from rotary_sampling import sample
from rotary_streaming import read_ids, write_manifest
from rotary_tokens import write
from rotary_transfer import config_for, model_for
from transformer_reference import exact


def load(path):
  return torch.load(path, weights_only=True, map_location="cpu")


def data(folder):
  values = [(11 * i + 7) % 37 for i in range(76)]
  train = write(folder / "train.u16le", values)
  valid = write(folder / "valid.u32le", list(reversed(values[:21])))
  return [train, valid]


def make_bundle(api, path, dtype, tied):
  torch.manual_seed(385)
  model = model_for(api, "cpu", tied).to(dtype)
  api.move_decoder(model, "cpu")
  config = config_for(tied)
  config["max_position_embeddings"] = 8 if tied else 128
  external = api.llama_state_dict(model)
  if tied:
    del external["lm_head.weight"]
  torch.save(dict(config=config, model=external), path)
  return model


def batches(path, device, epoch=0, shuffle=False):
  values = torch.tensor(read_ids(path))
  rows = [values[i:i + 8] for i in range(0, len(values) - 1, 7)]
  if shuffle:
    result = []
    for i in range(0, len(rows), 4):
      block = rows[i:i + 4]
      seed = 41 + epoch * ((len(rows) + 3) // 4) + i // 4
      order = torch.randperm(len(block), generator=torch.Generator().manual_seed(seed))
      result.extend(block[j] for j in order)
    rows = result
  for i in range(0, len(rows), 2):
    group = rows[i:i + 2]
    ids = pad_sequence(group, batch_first=True).to(device)
    mask = torch.arange(ids.size(1)) < torch.tensor([len(row) for row in group])[:, None]
    yield ids, mask.to(device)


def score(model, ids, mask):
  scores = model(ids, mask)[:, :-1][mask[:, 1:]]
  labels = ids[:, 1:][mask[:, 1:]]
  return functional.cross_entropy(scores, labels, reduction="sum"), int((scores.argmax(-1) == labels).sum())


def oracle(initial, paths, device, shuffle):
  model = Reference(**initial.config).to(device)
  model.load_state_dict(initial.state_dict())
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.0006)
  snapshots = []
  for epoch in range(2):
    train = list(batches(paths[0], device, epoch, shuffle))
    for start in range(0, len(train), 2):
      optimizer.zero_grad(set_to_none=True)
      tokens = 0
      for ids, mask in train[start:start + 2]:
        loss, _ = score(model, ids, mask)
        loss.backward()
        tokens += int(mask[:, 1:].sum())
      for parameter in model.parameters():
        parameter.grad.div_(tokens)
      torch.nn.utils.clip_grad_norm_(model.parameters(), 0.25)
      optimizer.step()
      snapshots.append(deepcopy((model.state_dict(), optimizer.state_dict())))
  with torch.no_grad():
    valid = [score(model, ids, mask) for ids, mask in batches(paths[1], device)]
  return snapshots, sum(float(loss) for loss, _ in valid) / 20, sum(hits for _, hits in valid)


def settings(shuffle):
  result = dict(GOO_SAMPLER="stream", GOO_CORPUS_FORMAT="u16le", GOO_EVAL_FORMAT="u32le",
    GOO_SEED="41", GOO_BATCH_SIZE="2", GOO_ACCUMULATE="2", GOO_MAX_GRAD_NORM="0.25",
    GOO_LEARNING_RATE="0.0006", GOO_EPOCHS="2")
  if shuffle:
    result.update(GOO_SAMPLER="shuffle", GOO_SHUFFLE_BATCHES="2", GOO_COMPACT_ATTENTION="1",
      GOO_LOSS_CHUNK_SIZE="5", GOO_CHECKPOINT_BLOCKS="1")
  return result


def check_export(api, command, checkpoint, native, device):
  state = load(checkpoint)
  config = state["settings"]["config"]
  target = checkpoint.with_suffix(".weights.pt")
  command({}, ["export_llama", checkpoint, target], native=native)
  assert target.stat().st_mode & 0o777 == 0o600
  weights = load(target)
  model = api.make_decoder(**config)
  model.load_state_dict(state["model"])
  exact(weights, api.llama_state_dict(model))
  tied = bool(config.get("tie_embeddings"))
  assert (weights["lm_head.weight"] is weights["model.embed_tokens.weight"]) == tied
  original = config_for(tied)
  imported = api.from_llama(original, weights)
  exact(imported.state_dict(), state["model"])
  control = Reference(**config).to(device)
  control.load_state_dict(state["model"])
  start = [7, 3, 2, 18]
  ids = torch.tensor([start], device=device)
  expected = sample(control, ids, None, 8, 9)[0].tolist()
  prompt = write(checkpoint.with_suffix(".prompt.u16le"), start)
  output = checkpoint.with_suffix(".answer.u16le")
  for cache in ["0", "1"]:
    command(dict(GOO_KV_CACHE=cache, GOO_NEW_TOKENS="9"),
      ["generate_ids", "u16le", checkpoint, prompt, output])
    assert read_ids(output) == expected


def compare(folder, command, api, device, native, dtype, tied):
  paths = data(folder)
  initial = folder / "initial.pt"
  complete, partial, result = [folder / f"{name}.pt" for name in ("complete", "partial", "result")]
  source = make_bundle(api, initial, dtype, tied)
  saved = initial.read_bytes()
  baseline, loss, correct = oracle(source, paths, device, tied)
  env = settings(tied)
  start = dict(env, GOO_INIT_LLAMA=str(initial))
  if not tied:
    start["GOO_CONTEXT"] = "7"
  command(dict(start, GOO_SAVE_STATE=str(complete)), paths)
  command(dict(start, GOO_SAVE_STATE=str(partial), GOO_MAX_UPDATES="2"), paths,
    native=native and not tied)
  assert initial.read_bytes() == saved
  initial.unlink()
  lines = command(dict(env, GOO_RESUME=str(partial), GOO_SAVE_STATE=str(result)), paths,
    native=native and tied)
  assert "resuming after update 2 in epoch 1" in lines
  state = load(result)
  exact(state, load(complete))
  assert state["updates"] == len(baseline) == 6
  assert state["training"]["tokens"] == 75 and state["validation"]["tokens"] == 20
  assert state["settings"]["initial_weights"] == "llama"
  expected = dict(source.config, max_length=8)
  if tied:
    expected["compact_attention"] = True
  assert state["settings"]["config"] == expected
  assert state["validation"]["correct"] == correct
  torch.testing.assert_close(state["validation"]["loss"], loss, atol=2e-5, rtol=1e-5)
  worst = 0.0
  for saved_state in (load(partial), state):
    index = saved_state["updates"] - 1
    actual = saved_state["model"], saved_state["optimizer"]
    torch.testing.assert_close(actual, baseline[index], check_device=False, atol=2e-5, rtol=1e-5)
    for name, matrix in saved_state["model"].items():
      assert matrix.dtype == torch.float32
      worst = max(worst, float((matrix - baseline[index][0][name].cpu()).abs().max()))
  check_export(api, command, partial, False, device)
  check_export(api, command, result, native and tied, device)
  print(device, dtype, "tied", tied, "6 updates, exact restart, export and generation passed",
    "max FP32 weight difference", worst)


def failures(folder, command, api):
  paths = data(folder)
  base = folder / "source.pt"
  target = folder / "existing.pt"
  source = make_bundle(api, base, torch.float32, True)
  target.write_bytes(b"keep this file")
  original = base.read_bytes()
  start = dict(settings(False), GOO_INIT_LLAMA=str(base), GOO_SAVE_STATE=str(target))
  for option, value in [
    ("GOO_WIDTH", "12"), ("GOO_LAYERS", "4"), ("GOO_FF_WIDTH", "15"),
    ("GOO_HEADS", "2"), ("GOO_KV_HEADS", "0"), ("GOO_TIE_EMBEDDINGS", "0"),
    ("GOO_VOCAB_SIZE", "38"), ("GOO_CONTEXT", "8"),
  ]:
    command({**start, option: value}, paths, error=option)
  command(dict(start, GOO_INIT_LLAMA=str(folder / "missing")), paths, error="must name a file")
  command(dict(start, GOO_RESUME=str(base)), paths, error="only one")
  command(dict(start, GOO_INIT_LLAMA=str(paths[1])), paths, error="separate from both inputs")
  command(dict(start, GOO_CORPUS_FORMAT="text"), paths, error="byte files")
  command(dict(start, GOO_INIT_LLAMA=str(target)), paths, error="initial weights separate")

  hard, link = folder / "hard", folder / "link"
  hard.hardlink_to(base)
  link.symlink_to(base)
  for alias in (base, hard, link):
    command(dict(start, GOO_SAVE_STATE=str(alias)), paths, error="initial weights separate")
    command({}, ["export_llama", base, alias], error="checkpoint and output separate")
    manifest = write_manifest(folder / "paths.json", [paths[0], alias])
    with patch.object(torch, "load", side_effect=AssertionError("read a shard as model weights")):
      command(dict(start, GOO_CORPUS_FORMAT="shards"), [manifest, paths[1]], error="checkpoints separate")
      command(dict(settings(False), GOO_RESUME=str(base), GOO_CORPUS_FORMAT="shards"),
        [manifest, paths[1]], error="checkpoints separate")
  assert base.read_bytes() == original
  bad = folder / "malformed.pt"
  env = dict(start, GOO_INIT_LLAMA=str(bad))
  config = config_for(True)
  weights = api.llama_state_dict(source)
  for data_in, message in [
    ([], "bundle"), (dict(model=weights), "bundle"), (dict(config=config, model=weights, extra=1), "bundle"),
    (dict(config=config, model=source.state_dict()), "number of decoder weights"),
    (dict(config=dict(config, max_position_embeddings=True), model=weights), "at least two"),
    (dict(config=dict(config, attention_bias=True), model=weights), "bias-free"),
    (dict(config=dict(config, rope_scaling={"factor": 2}), model=weights), "unscaled"),
    (dict(config=config, model=weights | {"lm_head.weight": weights["lm_head.weight"].clone()}), "tied"),
  ]:
    torch.save(data_in, bad)
    command(env, paths, error=message)
  bad.write_bytes(b"truncated")
  with patch.object(torch, "load", wraps=torch.load) as read:
    command(env, paths, error="could not read GOO_INIT_LLAMA")
    read.assert_called_once_with(str(bad), map_location="cpu", weights_only=True)
  assert target.read_bytes() == b"keep this file"

  # The most recent untied run supplied this complete checkpoint.
  complete = folder / "complete.pt"
  args = ["export_llama", bad, target]
  for key, value, message in [
    ("rms_norm_eps", 0.0, "rms_norm_eps"), ("rope_theta", float("inf"), "rope_theta"),
    ("padding_idx", 999, "padding_idx"), ("padding_idx", False, "normalization"),
    ("unrecognized", True, "decoder configuration"),
  ]:
    state = load(complete)
    state["settings"]["config"][key] = value
    torch.save(state, bad)
    command({}, args, error=message)
  state = load(complete)
  state["settings"]["initial_weights"] = "unknown"
  torch.save(state, bad)
  command({}, args, error="unknown initial weights")
  state = load(complete)
  state["model"]["norm.weight"][3] = float("inf")
  torch.save(state, bad)
  command({}, args, error="invalid checkpoint weights")
  command(dict(settings(False), GOO_RESUME=str(complete), GOO_CONTEXT="5"), paths,
    error="GOO_CONTEXT conflicts")
  command(dict(settings(False), GOO_RESUME=str(complete), GOO_WIDTH="22"), paths,
    error="GOO_WIDTH conflicts")
  command(dict(settings(False), GOO_RESUME=str(complete), GOO_LEARNING_RATE="0.1"), paths,
    error="settings or input contents changed")
  assert target.read_bytes() == b"keep this file"

  failure = OSError("weight export interrupted")
  files = set(folder.iterdir())

  def fail_write(weights, output):
    output.write_bytes(b"incomplete")
    raise failure

  with patch.object(torch, "save", side_effect=fail_write):
    try:
      command({}, ["export_llama", complete, target])
    except OSError as err:
      assert err is failure
    else:
      raise AssertionError("missing weight export error")
  assert set(folder.iterdir()) == files and target.read_bytes() == b"keep this file"
  print("initial weight conflicts, shard aliases, malformed data and failed weight export passed")


def check_initial(folder, command, api, device, native):
  compare(folder, command, api, device, native, torch.float32, False)
  compare(folder, command, api, device, native, torch.bfloat16, True)
  compare(folder, command, api, device, False, torch.float16, False)
  if device == "cpu":
    failures(folder, command, api)
