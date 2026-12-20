"""Check text generation from the same IDs on both hosts."""

from functools import partial
from hashlib import sha256
import json
import sys
from pathlib import Path
from unittest.mock import patch

import torch
from tokenizers import Tokenizer, models

from rotary_adapter_training import control
from rotary_initial import data, load, make_bundle, settings
from rotary_reference import Reference
from rotary_sampling import sample
from rotary_streaming import read_ids, write_manifest
from rotary_tokenizer import ENV, fixture
from rotary_tokens import write
from transformer_reference import exact


def run_prompt(folder, command, env, checkpoint, codec, model, limit, device, native,
    special=True, skip=True, count=12, stop=False, legacy=False):
  text = "ＲＥＤ \r\n猫 <added>\n"
  prompt = folder / "request.txt"
  prompt.write_bytes(text.encode())
  ids = codec.encode(text, add_special_tokens=special).ids
  source = torch.tensor([ids], device=device)
  expected = sample(model, source, None, limit, count, 0.8, 4, 73)[0].tolist()
  options = dict(env, GOO_TOP_K="4", GOO_NEW_TOKENS=str(count), GOO_TEMPERATURE="0.8",
    GOO_SEED="73", GOO_KV_CACHE=str(int(native)))
  if not special:
    options["GOO_ADD_SPECIAL_TOKENS"] = "0"
  if not skip:
    options["GOO_SKIP_SPECIAL_TOKENS"] = "0"
  if stop:
    options["GOO_STOP_ID"] = str(expected[len(ids)])
    expected = expected[:len(ids) + 1]
  result = folder / "request.u16le"
  reply = folder / "reply.txt"
  tokens = write(folder / "prompt.u16le", ids)
  command(options, ["generate_ids", "u16le", checkpoint, tokens, result])
  assert read_ids(result) == expected
  previous = checkpoint.read_bytes()
  lines = command(options, ["generate_text", checkpoint, prompt, reply], native=native)
  assert any("no tokenizer digest" in line for line in lines) == legacy
  assert reply.read_bytes() == codec.decode(expected, skip_special_tokens=skip).encode()
  assert reply.stat().st_mode & 0o777 == 0o600
  assert text.encode() == prompt.read_bytes() and checkpoint.read_bytes() == previous


def dense(folder, command, device, native):
  path = folder / "tokenizer.json"
  moved = folder / "copy.json"
  moved.write_bytes(path.read_bytes())
  codec = Tokenizer.from_file(str(path))
  codec.no_padding()
  codec.no_truncation()
  digest = sha256(path.read_bytes()).hexdigest()
  train, valid = folder / "train.u16le", folder / "valid.u32le"
  old = folder / "trained.pt"
  part, completed = folder / "partial.pt", folder / "text.pt"
  env = dict(ENV, GOO_TOKENIZER=str(path), GOO_SAMPLER="shuffle", GOO_SHUFFLE_BATCHES="3",
    GOO_CORPUS_FORMAT="u16le", GOO_EVAL_FORMAT="u32le")
  command(dict(env, GOO_SAVE_STATE=str(part), GOO_MAX_UPDATES="2"), [train, valid])
  resumed = dict(env, GOO_TOKENIZER=str(moved), GOO_SAVE_STATE=str(completed), GOO_RESUME=str(part))
  command(resumed, [train, valid], native=native)
  full = load(completed)
  assert full["settings"].pop("tokenizer_sha256") == digest
  exact(full, load(old))
  assert load(part)["settings"]["tokenizer_sha256"] == digest
  model = Reference(**full["settings"]["config"]).to(device).eval()
  for checkpoint in (old, part, completed):
    model.load_state_dict(load(checkpoint)["model"])
    run_prompt(folder, command, env, checkpoint, codec, model, 10, device,
      native and checkpoint == part, legacy=checkpoint == old)
  run_prompt(folder, command, env, completed, codec, model, 10, device, native, skip=False, count=0)
  run_prompt(folder, command, env, completed, codec, model, 10, device, False, special=False, stop=True)
  run_prompt(folder, command, env, completed, codec, model, 10, device, native, special=False, skip=False)
  print(device, "matched tracked, unbound, partial, normalized, stopped and cached text outputs")
  return env, completed


def adapters(folder, command, api, device, native):
  folder.mkdir()
  initial = folder / "base.pt"
  source = make_bundle(api, initial, torch.float32, False)
  path = folder / "tokenizer.json"
  codec = fixture(path)
  codec.add_tokens([f"item{i}" for i in range(9, 37)])
  codec.save(str(path))
  paths = data(folder)
  env = dict(ENV, GOO_TOKENIZER=str(path), GOO_INIT_LLAMA=str(initial))
  options = dict(settings(False), **env, GOO_CONTEXT="7")
  part, resumed = folder / "partial.pt", folder / "final.pt"
  command(dict(options, GOO_LORA_RANK="3", GOO_SAVE_STATE=str(part), GOO_MAX_UPDATES="2"), paths)
  command(dict(options, GOO_RESUME=str(part), GOO_SAVE_STATE=str(resumed)), paths, native=native)
  digest = sha256(path.read_bytes()).hexdigest()
  model = control(source, ["q_proj", "v_proj"], 3, 3, device).eval()
  for checkpoint in (part, resumed):
    state = load(checkpoint)
    assert state["settings"]["tokenizer_sha256"] == digest
    changed = model.load_state_dict(state["adapter"]["factors"], strict=False)
    assert not changed.unexpected_keys and all("lora" not in key for key in changed.missing_keys)
    run_prompt(folder, command, env, checkpoint, codec, model, 8, device,
      native and checkpoint == resumed, skip=False)
  print(device, "adapter prompts and decoded continuations matched before and after restart")


def failures(folder, command, env, saved, native):
  path = Path(env["GOO_TOKENIZER"])
  prompt, output = folder / "request.txt", folder / "reply.txt"
  output.write_bytes(b"protected")
  args = ["generate_text", saved, prompt, output]
  other = folder / "other.json"
  contents = json.loads(path.read_bytes())
  vocab = contents["model"]["vocab"]
  vocab["blue"], vocab["red"] = vocab["red"], vocab["blue"]
  other.write_text(json.dumps(contents))
  swapped = dict(env, GOO_TOKENIZER=str(other))
  data = [folder / "train.u16le", folder / "valid.u32le"]

  def reject(error, options=env, files=args, compiled=False):
    before = {p: p.read_bytes() for p in folder.iterdir() if p.is_file()}
    entries = set(folder.iterdir())
    command(options, files, error=error, native=compiled)
    assert set(folder.iterdir()) == entries
    assert all(p.read_bytes() == value for p, value in before.items())

  reject("expected generate_text", files=args[:-1])
  reject("GOO_TOKENIZER must name", ENV)
  reject("GOO_TOKENIZER must name", dict(env, GOO_TOKENIZER=str(folder / "absent")))
  reject("does not match", swapped, compiled=native)
  reject("GOO_SKIP_SPECIAL_TOKENS", dict(env, GOO_SKIP_SPECIAL_TOKENS="yes"))
  reject("GOO_ADD_SPECIAL_TOKENS", dict(env, GOO_ADD_SPECIAL_TOKENS="-1"))
  reject("does not match", dict(swapped, GOO_RESUME=str(saved)), data)
  reject("does not match", dict(env, GOO_RESUME=str(saved), GOO_TOKENIZER=""), data)
  reject("without GOO_TOKENIZER", dict(env, GOO_RESUME=str(folder / "trained.pt")), data)
  reject("exceeds the model", dict(env, GOO_VOCAB_SIZE="8"), data)
  reject("requires packed", dict(env, GOO_EVAL_FORMAT="text"), data)
  reject("separate", dict(env, GOO_SAVE_STATE=str(path)), data)
  reject("separate", files=[*args[:-1], path])
  alias = folder / "alias.json"
  alias.hardlink_to(path)
  reject("separate", files=[*args[:-1], alias])
  reject("separate", files=["generate_ids", "u16le", saved, data[0], alias])
  reject("separate", files=["export_llama", saved, alias])
  reject("separate", files=[*args[:2], alias, output])
  reject("separate", files=[*args[:-1], prompt])
  with patch.dict(sys.modules, {"tokenizers": None}):
    reject("install tokenizers")
    command(dict(ENV, GOO_NEW_TOKENS="0"), ["generate_ids", "u16le", saved,
      folder / "prompt.u16le", folder / "ids.u16le"])
  with patch.object(Path, "replace", side_effect=OSError("interrupted reply")):
    reject("interrupted reply")
  with patch.object(Path, "write_bytes", return_value=0):
    reject("short generation output write")

  bad = folder / "malformed.pt"
  state = load(saved)
  state["settings"]["tokenizer_sha256"] = []
  torch.save(state, bad)
  reject("does not match", files=["generate_text", bad, prompt, output])
  state["settings"].pop("token_format")
  torch.save(state, bad)
  reject("requires a packed checkpoint", files=["generate_text", bad, prompt, output])
  prompt.write_bytes(b"\xff")
  reject("utf-8")
  prompt.write_bytes(b"")
  reject("nonempty tokenized prompt", dict(env, GOO_ADD_SPECIAL_TOKENS="0"))
  prompt.write_bytes(b"red " * 9)
  reject("within max_length", compiled=native)
  prompt.write_bytes(b"blue " * 8)
  command(dict(env, GOO_NEW_TOKENS="0"), args)
  assert output.read_text() == " ".join(["blue"] * 8)
  print("tokenizer mismatch, prompt lengths, UTF-8, file aliases and interrupted writes passed")


def sparse(folder, command, native):
  folder.mkdir()
  path = folder / "tokenizer.json"
  # Serialize a compact vocabulary first to avoid a warning for missing indices.
  raw = json.loads(Tokenizer(models.WordLevel({"red": 0, "blue": 1})).to_str())
  raw["model"]["vocab"] = {"red": 1, "blue": 3}
  path.write_text(json.dumps(raw))
  train = write(folder / "train.u16le", [1, 3] * 10)
  valid = write(folder / "valid.u32le", [3, 3, 1])
  manifest = write_manifest(folder / "validation.json", [valid])
  saved = folder / "padded.pt"
  env = dict(ENV, GOO_SAMPLER="stream", GOO_EPOCHS="1", GOO_TOKENIZER=str(path),
    GOO_VOCAB_SIZE="6", GOO_CORPUS_FORMAT="u16le", GOO_EVAL_FORMAT="shards", GOO_SAVE_STATE=str(saved))
  for missing in (0, 2, 4):
    write(valid, [1, 3, missing])
    command(env, [train, manifest], error="unassigned tokenizer ID")
    assert not saved.exists()
  write(valid, [1, 3, 1])
  command(env, [train, manifest], native=native)
  state = load(saved)
  assert state["settings"]["config"]["vocab_size"] == 6
  state["model"]["head.weight"].zero_()
  torch.save(state, saved)
  prompt, output = folder / "word", folder / "result"
  prompt.write_text("red")
  args = ["generate_text", saved, prompt, output]
  command(dict(env, GOO_NEW_TOKENS="0"), args)
  assert output.read_bytes() == b"red"
  command(dict(env, GOO_NEW_TOKENS="1"), args, error="unassigned tokenizer ID in generated", native=native)
  assert output.read_bytes() == b"red"
  print("sparse tokenizer, padded rows, unassigned validation and generated IDs passed")


def check_text(folder, command, api, device, native):
  env, saved = dense(folder, command, device, native)
  adapters(folder / "adapters", partial(command, defaults=False), api, device, native)
  if device == "cpu":
    failures(folder, command, env, saved, native)
    sparse(folder / "sparse", command, native)
