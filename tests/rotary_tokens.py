"""Check unsigned token windows, resumable training and packed continuations."""

import json
from struct import pack
from unittest.mock import patch

import torch

from rotary_reference import Reference
from rotary_sampling import sample, states
from rotary_streaming import Stream, read_ids, write_manifest
from transformer_reference import exact


def write(path, ids):
  unit = "H" if path.suffix == ".u16le" else "I"
  path.write_bytes(pack(f"<{len(ids)}{unit}", *ids))
  return path


def part(folder, name, count, seed):
  ids = [(i * 117 + seed) % 517 for i in range(count)]
  ids[0], ids[-1] = 0, 516
  return write(folder / name, ids)


def check_packed(folder, run, command, compare, device, native):
  train = [part(folder, "start.u16le", 2, 1), part(folder, "middle.u32le", 47, 2),
    part(folder, "end.u16le", 49, 3)]
  train.append(train[0])
  valid = [part(folder, "first.u32le", 19, 4), part(folder, "second.u16le", 24, 5)]
  data = Stream(train, valid, shuffle=True, group=3, vocab=517)
  compare(folder, *data.paths(folder), False, data)
  if device == "cpu" or torch.cuda.is_bf16_supported():
    compare(folder, *data.paths(folder), True, data, cross=False)
    compare(folder, *data.paths(folder), True, data, cross=False, compact=True)
  chunked_restart(folder, data, run, command, device, native)
  chunked_restart(folder, data, run, command, device, native, kv_heads=1)
  chunked_restart(folder, data, run, command, device, native, kv_heads=1, replay=True)
  chunked_restart(folder, data, run, command, device, native, kv_heads=1, replay=True, tied=True)
  single = Stream([part(folder, "train.u16le", 125, 6)], [part(folder, "valid.u32le", 38, 7)],
    vocab=517)
  compare(folder, *single.paths(folder), False, single, cross=False)
  generation(folder, command, device, native)
  compare(folder, *single.paths(folder), False, single, cross=False, compact=True)
  generation(folder, command, device, False)
  if device == "cpu":
    failures(folder, run, command)
  high_ids(folder, run, command, device, native)


def chunked_restart(folder, data, run, command, device, native, kv_heads=0, replay=False, tied=False):
  train, valid = data.paths(folder)
  target = folder / "trained.pt"
  load = lambda: torch.load(target, weights_only=True)
  modes = ["fp32"]
  if device == "cpu" or torch.cuda.is_bf16_supported():
    modes.append("bf16")
  for precision in modes:
    settings = dict(data.options, GOO_SAVE_STATE=str(target), GOO_PRECISION=precision,
      GOO_COMPACT_ATTENTION="1", GOO_LOSS_CHUNK_SIZE="5", GOO_KV_HEADS=str(kv_heads),
      GOO_CHECKPOINT_BLOCKS=str(int(replay)), GOO_TIE_EMBEDDINGS=str(int(tied)))
    lines = run(settings, train, valid)
    baseline = load()
    assert baseline["updates"] == 6 and baseline["settings"]["loss_chunk_size"] == 5
    config = baseline["settings"]["config"]
    assert "loss_chunk_size" not in config and "checkpoint_blocks" not in config
    assert baseline["settings"].get("checkpoint_blocks") is (True if replay else None)
    assert config.get("kv_heads") == (kv_heads or None)
    assert config.get("tie_embeddings") is (True if tied else None)
    weights = baseline["model"]
    assert (weights["head.weight"].data_ptr() == weights["tokens.weight"].data_ptr()) == tied
    assert len(baseline["optimizer"]["state"]) == len(weights) - int(tied)
    for name in ["k_proj", "v_proj"]:
      assert baseline["model"][f"blocks.0.{name}.weight"].shape == (8 * (kv_heads or 2), 16)
    report = run(dict(settings, GOO_MAX_UPDATES="1"), train, valid)
    assert report == [lines[0], "stopped after update 1 in epoch 1"]
    state = load()
    assert state["version"] == 2 and state["partial"]["batches"] == 2
    resume = dict(settings, GOO_RESUME=str(target))
    original = target.read_bytes()
    run(dict(resume, GOO_TIE_EMBEDDINGS="0" if tied else "1"), train, valid,
      error="settings or input contents changed")
    run(dict(resume, GOO_CHECKPOINT_BLOCKS="0" if replay else "1"), train, valid,
      error="settings or input contents changed")
    run(dict(resume, GOO_CHECKPOINT_BLOCKS="2"), train, valid, error="GOO_CHECKPOINT_BLOCKS")
    run(dict(resume, GOO_KV_HEADS="2" if kv_heads else "1"), train, valid,
      error="settings or input contents changed")
    for change in ("0", "7"):
      run(dict(resume, GOO_LOSS_CHUNK_SIZE=change), train, valid, error="settings or input contents changed")
    for bad in ("-1", "1.5", "2147483648"):
      run(dict(resume, GOO_LOSS_CHUNK_SIZE=bad), train, valid, error="GOO_LOSS_CHUNK_SIZE")
    assert original == target.read_bytes()
    report = run(dict(resume, GOO_MAX_UPDATES="5"), train, valid, native=native)
    assert report == ["resuming after update 1 in epoch 1", lines[1], "stopped after update 5 in epoch 2"]
    assert run(resume, train, valid) == ["resuming after update 5 in epoch 2", lines[2]]
    exact(load(), baseline)
    print(device, precision, kv_heads or 2, "KV heads, replay", replay, "tied", tied,
      "chunk size 5, compact and exact restarts at 1 and 5 passed")
  generation(folder, command, device, native and bool(kv_heads))


def generation(folder, command, device, native):
  path = folder / "trained.pt"
  original = path.read_bytes()
  state = torch.load(path, weights_only=True)
  control = Reference(**state["settings"]["config"]).to(device)
  control.load_state_dict(state["model"])
  control.eval()
  tokens = [257, 0, 516, 301]
  ids = torch.tensor([tokens], device=device)
  expected = sample(control, ids, None, 10, 14, 0.8, 300, 73)
  before = states(device)
  for unit in ["u16le", "u32le"]:
    prompt = write(folder / f"query.{unit}", tokens)
    result = folder / f"result.{unit}"
    args = ["generate_ids", unit, path, prompt, result]
    options = dict(GOO_TOP_K="300", GOO_NEW_TOKENS="14", GOO_TEMPERATURE="0.8", GOO_SEED="73")
    for compiled in [False, True] if native and unit == "u16le" else [False]:
      command(options, args, native=compiled)
      assert result.read_bytes().startswith(prompt.read_bytes())
      assert read_ids(result) == expected[0].tolist()
      assert result.stat().st_mode & 0o777 == 0o600
    command(dict(options, GOO_KV_CACHE="0"), args)
    assert read_ids(result) == expected[0].tolist()
    command(dict(options, GOO_NEW_TOKENS="0"), args)
    assert result.read_bytes() == prompt.read_bytes()
    command(dict(options, GOO_STOP_ID=str(int(expected[0, len(tokens)]))), args)
    assert read_ids(result) == expected[0, :len(tokens) + 1].tolist()
  exact(states(device), before)
  assert path.read_bytes() == original
  print(device, "packed prompts, zero predictions, sliding context, top-k and early stopping passed")


def high_ids(folder, run, command, device, native):
  # Keep the hidden width small to exercise the full vocabulary on CPU and CUDA.
  train = write(folder / "large.u32le", [65536, 65535, 262143, 0, 257])
  valid = write(folder / "large_valid.u32le", [0, 65537, 262143])
  model = folder / "large.pt"
  opts = dict(GOO_SAMPLER="shuffle", GOO_SAVE_STATE=str(model), GOO_CONTEXT="2",
    GOO_BATCH_SIZE="1", GOO_ACCUMULATE="1", GOO_VOCAB_SIZE="262144", GOO_EPOCHS="1",
    GOO_CORPUS_FORMAT="u32le", GOO_EVAL_FORMAT="u32le", GOO_WIDTH="2", GOO_FF_WIDTH="4",
    GOO_HEADS="1", GOO_LAYERS="1")
  run(dict(opts, GOO_MAX_UPDATES="1"), train, valid)
  run(dict(opts, GOO_RESUME=str(model)), train, valid, native=native)
  state = torch.load(model, map_location="cpu", weights_only=True)
  assert state["updates"] == 2 and state["training"]["tokens"] == 4
  assert state["model"]["tokens.weight"].shape == (262144, 2)
  prompt = write(folder / "wide.u32le", [65536, 262143])
  result = folder / "wide_out.u32le"
  command({}, ["generate_ids", "u16le", model, prompt, result], error="use u32le")
  assert not result.exists()
  control = Reference(**state["settings"]["config"]).to(device)
  control.load_state_dict(state["model"])
  control.eval()
  ids = torch.tensor([read_ids(prompt)], device=device)
  expected = sample(control, ids, None, 3, 4)
  options = dict(GOO_TOP_K="262144", GOO_STOP_ID="-1", GOO_NEW_TOKENS="4")
  command(options, ["generate_ids", "u32le", model, prompt, result])
  assert read_ids(result) == expected[0].tolist()
  # Force the next greedy prediction to use the largest ID, including its high bytes.
  winner = int(expected[0, 2])
  head = state["model"]["head.weight"]
  head[[winner, -1]] = head[[-1, winner]]
  torch.save(state, model)
  options["GOO_STOP_ID"] = "262143"
  command(options, ["generate_ids", "u32le", model, prompt, result])
  assert read_ids(result) == [65536, 262143, 262143]
  print(device, "262144-entry model trained, resumed, and generated ID 262143")


def failures(folder, run, command):
  train = write(folder / "a.u32le", [1, 2, 3, 4])
  valid = write(folder / "b.u16le", [2, 7, 1])
  model = folder / "protected.pt"
  opts = dict(GOO_SAMPLER="stream", GOO_CORPUS_FORMAT="u32le", GOO_EVAL_FORMAT="u16le",
    GOO_SAVE_STATE=str(model), GOO_EPOCHS="1")
  run(opts, train, valid)
  previous = model.read_bytes()
  prompt = write(folder / "input.u16le", [1, 255])
  target = folder / "output.u16le"
  target.write_bytes(b"original")
  args = ["generate_ids", "u16le", model, prompt, target]
  command({}, ["generate", model, prompt, target], error="use generate_ids")
  command({}, ["generate_ids", "text", *args[2:]], error="expected generate_ids")
  command({}, args[:-1], error="expected generate_ids")
  command({}, [*args[:-1], prompt], error="separate")
  command({}, [*args[:-1], model], error="separate")
  command(dict(GOO_TOP_K="257"), args, error="GOO_TOP_K")
  command(dict(GOO_STOP_ID="256"), args, error="GOO_STOP_ID")
  for data, reason in [(b"", "max_length"), (bytes(22), "max_length"),
    (bytes(3), "incomplete prompt ID"), (pack("<H", 256), "outside vocabulary")]:
    prompt.write_bytes(data)
    command({}, args, error=reason)
  assert target.read_bytes() == b"original"

  for value in ["1", "262145", "-1", "2.0"]:
    run(dict(opts, GOO_VOCAB_SIZE=value), train, valid, error="GOO_VOCAB_SIZE")
  run(dict(opts, GOO_SAMPLER="random"), train, valid, error="packed IDs require")
  run(dict(opts, GOO_EVAL_FORMAT="text"), train, valid, error="keep byte files")
  run(dict(opts, GOO_VOCAB_SIZE="256", GOO_CORPUS_FORMAT="text"),
    train, valid, error="keep byte files")
  run(dict(opts, GOO_VOCAB_SIZE="512", GOO_EVAL_FORMAT="text"),
    train, valid, error="require GOO_VOCAB_SIZE=256")
  mixed = write_manifest(folder / "mixed.json", [train, folder / "query.raw"])
  (folder / "query.raw").write_bytes(b"abc")
  run(dict(opts, GOO_CORPUS_FORMAT="shards"), mixed, valid, error="keep byte files")

  # An invalid last ID, even beyond the first digest chunk, must fail
  # before the initial validation or an otherwise valid first update.
  bad = folder / "invalid.u32le"
  with patch.object(torch.nn.Embedding, "forward", side_effect=AssertionError("too late")):
    for data, reason in [(bytes(7), "incomplete token ID"), (bytes(4), "at least two token IDs"),
      (bytes(1024 ** 2) + pack("<I", 2**32 - 1), "token ID 4294967295")]:
      bad.write_bytes(data)
      run(opts, bad, valid, error=reason)
    write(prompt, [0, 65535])
    run(opts, train, prompt, error="token ID 65535")
  assert model.read_bytes() == previous

  # The same bytes can be legal in both widths. Keep the format in
  # the ordered fingerprint even when both manifests use one file.
  manifest = write_manifest(folder / "width.json", [train])
  opts.update(GOO_CORPUS_FORMAT="shards")
  run(opts, manifest, valid)
  previous = model.read_bytes()
  resume = dict(opts, GOO_RESUME=str(model), GOO_EPOCHS="2")
  manifest.write_text(json.dumps([{"path": train.name, "format": "u16le"}]))
  run(resume, manifest, valid, error="contents changed")
  write_manifest(manifest, [train])
  run(dict(resume, GOO_VOCAB_SIZE="512"), manifest, valid, error="settings")
  assert model.read_bytes() == previous

  # Identical IDs and row order produce identical training even when the
  # original representation and checkpoint settings differ.
  left = torch.load(model, weights_only=True)
  a, b = folder / "a.bytes", folder / "b.bytes"
  a.write_bytes(bytes(read_ids(train)))
  b.write_bytes(bytes(read_ids(valid)))
  run(dict(opts, GOO_CORPUS_FORMAT="text", GOO_EVAL_FORMAT="text"), a, b)
  right = torch.load(model, weights_only=True)
  for key in ["model", "optimizer", "training", "validation", "cpu_rng"]:
    exact(left[key], right[key])
  write(prompt, [2, 3])
  command(dict(GOO_NEW_TOKENS="0"), args)
  assert read_ids(target) == [2, 3]
  print("format changes, invalid high IDs, failed outputs and byte equivalence passed")
