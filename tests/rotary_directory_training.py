"""Run the trainer with real safetensors files and a matching local bundle."""

import sys
from unittest.mock import patch

import torch

from rotary_initial import data, load, settings
from rotary_streaming import read_ids, write_manifest
from rotary_tokens import write
from rotary_pairs import examples, write_pairs
from rotary_scoring import check_scores
from transformer_reference import exact


def prepare(folder, tied):
  # Import after the test directory leaves sys.path so tests/kernels.py
  # cannot shadow the optional Transformers dependency of the same name.
  from transformers import LlamaConfig, LlamaForCausalLM

  torch.manual_seed(27)
  net = LlamaForCausalLM(LlamaConfig(vocab_size=37, hidden_size=24, num_attention_heads=3,
    num_key_value_heads=1, num_hidden_layers=2, intermediate_size=33, max_position_embeddings=64,
    tie_word_embeddings=tied, rms_norm_eps=0.000003, pad_token_id=7))
  if tied:
    net.to(dtype=torch.bfloat16)
  single, sharded, bundle = [folder / name for name in ("single", "sharded", "base.pt")]
  net.save_pretrained(single, max_shard_size="1MB")
  net.save_pretrained(sharded, max_shard_size="4KB")
  torch.save(dict(config=net.config.to_dict(), model=net.state_dict()), bundle)
  return net, single, sharded, bundle


def check_directory_exports(command, api, folder, env, device, native, paths, trained_weights):
  from transformers import LlamaForCausalLM

  for name, checkpoint in zip(["partial", "trained"], paths, strict=True):
    out = folder / f"published-{name}"
    settings = dict(env, GOO_EXPORT_SHARD_BYTES="3000") if name == "partial" else env
    command(settings, ["export_llama_dir", checkpoint, out], native=native and name == "trained")
    assert (out / "model.safetensors.index.json").is_file() == (name == "partial")
    original = trained_weights
    if name == "partial":
      destination = folder / "partial.pt"
      command(env, ["export_llama", checkpoint, destination])
      original = load(destination)
    remote = LlamaForCausalLM.from_pretrained(out, local_files_only=True, attn_implementation="eager")
    assert remote.config.max_position_embeddings == 8
    exact(dict(remote.state_dict()), original)
    local = api.move_decoder(api.from_llama_dir(out), device)
    remote.to(device)
    ids = torch.tensor([[1, 2, 4, 7]], device=device)
    with torch.no_grad():
      scores = remote(input_ids=ids, use_cache=False).logits
      torch.testing.assert_close(local(ids), scores, atol=1e-5, rtol=1e-4)
      for _ in range(4):
        last = remote(input_ids=ids, use_cache=False).logits[:, -1].argmax(-1, keepdim=True)
        ids = torch.cat((ids, last), dim=1)
    assert torch.equal(api.generate(local, ids[:, :4], max_new_tokens=4), ids)
    contents = {p: p.read_bytes() for p in out.iterdir()}
    command(settings, ["export_llama_dir", checkpoint, out], error="new model directory")
    assert contents == {p: p.read_bytes() for p in out.iterdir()}
  absent = folder / "absent"
  command(dict(env, GOO_EXPORT_SHARD_BYTES="0"), ["export_llama_dir", paths[1], absent],
    error="GOO_EXPORT_SHARD_BYTES")
  assert not absent.exists()
  print(device, folder.name, "partial and complete directory exports matched both readers")


def check_run(folder, command, api, device, native, adapted):
  folder.mkdir()
  net, single, sharded, bundle = prepare(folder, adapted)
  items = examples(7)
  dataset = write_pairs(folder / "candidates.jsonl", items)
  settings_for_scores = dict(GOO_PYTHON=sys.executable, GOO_CONTEXT="9")
  check_scores(command, settings_for_scores, sharded if adapted else single, dataset, items,
    net.float().to(device).eval(), device, native, batch=2, chunk=3)
  net.cpu()
  command(settings_for_scores, ["score_pairs", single, dataset, single / "model.safetensors"],
    error="keep model files separate")
  paths = data(folder)
  shared = dict(settings(True), GOO_CONTEXT="7", GOO_PYTHON=sys.executable)
  if adapted:
    shared.update(GOO_LORA_RANK="2", GOO_LORA_ALPHA="4")
  complete, part, result, export = [folder / file for file in ("full.pt", "part.pt", "run.pt", "dense.pt")]
  command(dict(shared, GOO_INIT_LLAMA=str(bundle), GOO_SAVE_STATE=str(complete)), paths)
  with patch.object(torch, "load", side_effect=AssertionError("unexpected pickle reader")):
    command(dict(shared, GOO_INIT_LLAMA=str(sharded), GOO_SAVE_STATE=str(part), GOO_MAX_UPDATES="2"), paths)
  command(dict(shared, GOO_INIT_LLAMA=str(single), GOO_SAVE_STATE=str(result), GOO_MAX_UPDATES="2"),
    paths, native=native and not adapted)
  exact(load(part), load(result))
  env = dict(GOO_PYTHON=sys.executable)
  if adapted:
    env["GOO_INIT_LLAMA"] = str(single)
  command(dict(shared | env, GOO_RESUME=str(part), GOO_SAVE_STATE=str(result)), paths, native=native and adapted)
  exact(load(complete), load(result))
  if adapted:
    command(dict(shared, GOO_INIT_LLAMA=str(bundle), GOO_RESUME=str(part), GOO_SAVE_STATE=str(result)), paths)
    exact(load(complete), load(result))
    env["GOO_INIT_LLAMA"] = str(sharded)
    factor_file = folder / "adapter.pt"
    command(env, ["export_lora", result, factor_file])
    layer = api.load_lora(api.from_llama_dir(single).float(), load(factor_file))
    expected = api.llama_state_dict(api.merge_lora(layer))
  else:
    state = load(result)
    layer = api.make_decoder(**state["settings"]["config"])
    layer.load_state_dict(state["model"])
    expected = api.llama_state_dict(layer)
  command(env, ["export_llama", result, export], native=native and adapted)
  weights = load(export)
  exact(weights, expected)
  check_directory_exports(command, api, folder, env, device, native, (part, result), weights)
  net.float().load_state_dict(weights, strict=True)
  config = net.config.to_dict() | dict(max_position_embeddings=8)
  model = api.move_decoder(api.from_llama(config, weights), device)
  start = [3, 4, 7, 9]
  ids = torch.tensor([start], device=device)
  tokens = api.generate(model, ids, max_new_tokens=9)[0].tolist()
  prompt = write(folder / "query.u16le", start)
  output = folder / "answer.u16le"
  command(dict(env, GOO_NEW_TOKENS="9"), ["generate_ids", "u16le", result, prompt, output])
  assert read_ids(output) == tokens
  print(device, "adapted", adapted, "bundle, single and sharded input, six updates, strict export and IDs matched")
  return paths, single, sharded, part, result


def invalid(folder, command, inputs):
  paths, single, sharded, part, result = inputs
  # Refuse links to each kind of model file even when the output or
  # the shard manifest lives in another directory.
  for base, files in [(single, ["model.safetensors"]), (sharded, ["config.json",
      "model.safetensors.index.json", next(sharded.glob("*.safetensors")).name])]:
    env = dict(settings(True), GOO_INIT_LLAMA=str(base), GOO_CONTEXT="7", GOO_LORA_RANK="2")
    for i, name in enumerate(files):
      target = base / name
      original = target.read_bytes()
      hard = folder / f"{base.name}_{i}.pt"
      hard.hardlink_to(target)
      link = folder / f"{base.name}_{i}.link"
      link.symlink_to(target.resolve())
      for alias in (target, hard, link):
        command(dict(env, GOO_SAVE_STATE=str(alias)), paths, error="model files separate")
        command(dict(env, GOO_RESUME=str(alias)), paths, error="model files separate")
        command(env, ["export_llama", result, alias], error="model files separate")
        command(env, ["export_lora", part, alias], error="model files separate")
        command(env, ["generate_ids", "u16le", result, paths[0], alias], error="model files separate")
      manifest = write_manifest(folder / "files.json", [paths[0], hard])
      command(dict(env, GOO_CORPUS_FORMAT="shards"), [manifest, paths[1]], error="model files separate")
      assert target.read_bytes() == original
    other = base / ("model.safetensors" if base == sharded else "model.safetensors.index.json")
    command(dict(env, GOO_SAVE_STATE=str(other)), paths, error="model files separate")
    assert not other.exists()
  with patch.dict(sys.modules, {"safetensors": None}):
    command(env, paths, error="install safetensors")
  original = result.read_bytes()
  config = sharded / "config.json"
  config.write_text(config.read_text().replace('"max_position_embeddings": 64', '"max_position_embeddings": 3'))
  command(dict(env, GOO_RESUME=str(part), GOO_SAVE_STATE=str(result)), paths, error="too short")
  assert result.read_bytes() == original
  print("protected model files and aliases, missing optional dependency and changed context passed")


def check_directories(folder, command, api, device, native):
  check_run(folder / "dense", command, api, device, native, False)
  inputs = check_run(folder / "adapted", command, api, device, native, True)
  if device == "cpu":
    invalid(folder, command, inputs)
