"""Compare the rotary adapter command with an independent PyTorch trainer."""

from copy import deepcopy
from io import BytesIO
import math
from unittest.mock import patch

import torch
from torch.nn.utils import clip_grad_norm_
from torch.utils.data import DataLoader

from rotary_initial import batches, data, load, make_bundle, score, settings
from rotary_lora import Combined, learnable
from rotary_reference import Reference
from rotary_sampling import sample
from rotary_streaming import read_ids, write_manifest
from rotary_tokens import write
from transformer_reference import exact


def control(source, targets, rank, alpha, device):
  model = Reference(**source.config).requires_grad_(False)
  model.load_state_dict(source.state_dict())
  torch.manual_seed(41)
  with torch.no_grad():
    for block in model.blocks:
      for name in targets:
        base = getattr(block, name)
        module = Combined(base.weight, rank, alpha / rank)
        bound = 1.0 / math.sqrt(base.in_features)
        module.lora_a.uniform_(-bound, bound)
        module.lora_b.zero_()
        setattr(block, name, module)
  model.to(device)
  if source.config.get("tie_embeddings"):
    model.tokens.weight = model.head.weight
  return model


def snapshot(optimizer):
  factors = optimizer.param_groups[0]["params"]
  return deepcopy(([p.grad for p in factors], [p.detach() for p in factors], optimizer.state_dict()))


def oracle(model, paths, device, shuffle):
  opt = torch.optim.AdamW(learnable(model), lr=0.0006)
  valid = list(batches(paths[1], device))
  entries, updates, factors = valid.copy(), [], []
  for epoch in range(2):
    train = list(batches(paths[0], device, epoch, shuffle))
    entries.extend(train + valid)
    for index in range(0, len(train), 2):
      opt.zero_grad(set_to_none=True)
      tokens = 0
      for ids, mask in train[index:index + 2]:
        loss, _ = score(model, ids, mask)
        loss.backward()
        tokens += int(mask[:, 1:].sum())
      for p in learnable(model):
        p.grad.div_(tokens)
      clip_grad_norm_(learnable(model), 0.25)
      opt.step()
      updates.append(snapshot(opt))
      factors.append({k: p.detach().cpu().clone() for k, p in model.named_parameters() if p.requires_grad})
  with torch.no_grad():
    result = [score(model, x, mask) for x, mask in valid]
  return entries, updates, factors, sum(float(loss) for loss, _ in result) / 20, sum(hits for _, hits in result)


def trace(command, env, paths):
  entries, steps, saves = [], [], []
  iterate, step, save = DataLoader.__iter__, torch.optim.AdamW.step, torch.save

  def capture(loader):
    for batch in iterate(loader):
      entries.append((batch["input_ids"], batch["attention_mask"]))
      yield batch

  def after(opt, *args, **kwargs):
    result = step(opt, *args, **kwargs)
    steps.append(snapshot(opt))
    return result

  def publish(state, file):
    saves.append(deepcopy(state))
    save(state, file)

  with patch.object(DataLoader, "__iter__", capture), patch.object(torch.optim.AdamW, "step", after):
    with patch.object(torch, "save", publish):
      command(dict(env, GOO_SAVE_EVERY="1"), paths)
  return entries, steps, saves


def inference(api, command, initial, checkpoint, device, native):
  state = load(checkpoint)
  env = dict(GOO_INIT_LLAMA=str(initial))
  output = checkpoint.with_suffix(".adapter.pt")
  command(env, ["export_lora", checkpoint, output], native=native)
  assert output.stat().st_mode & 0o777 == 0o600
  adapter = load(output)
  exact(adapter, state["adapter"])
  raw = load(initial)
  net = api.from_llama(raw["config"], raw["model"]).float()
  api.load_lora(net, adapter)
  output = checkpoint.with_suffix(".weights.pt")
  command(env, ["export_llama", checkpoint, output], native=native)
  weights = load(output)
  exact(weights, api.llama_state_dict(api.merge_lora(net)))
  dense = api.from_llama(raw["config"], weights)
  reference = Reference(**dense.config).to(device)
  reference.load_state_dict(dense.state_dict())
  start = [7, 3, 2, 18]
  expected = sample(reference, torch.tensor([start], device=device), None, 8, 9)[0].tolist()
  prompt = write(checkpoint.with_suffix(".prompt.u16le"), start)
  output = checkpoint.with_suffix(".answer.u16le")
  for cache in ["0", "1"]:
    command(dict(env, GOO_KV_CACHE=cache, GOO_NEW_TOKENS="9"),
      ["generate_ids", "u16le", checkpoint, prompt, output])
    assert read_ids(output) == expected


def train(folder, command, api, device, native, tied):
  paths = data(folder)
  initial = folder / "base.pt"
  full, stop, result = [folder / f"{name}.pt" for name in ("run", "stage", "restarted")]
  source = make_bundle(api, initial, torch.bfloat16 if tied else torch.float32, tied)
  original = initial.read_bytes()
  targets = ["k_proj", "v_proj", "q_proj", "down_proj"] if tied else ["q_proj", "v_proj"]
  rank, alpha = 3, 5.0 if tied else 3.0
  model = control(source, targets, rank, alpha, device)
  expected, updates, factors, loss, hits = oracle(model, paths, device, tied)
  options = dict(settings(tied), GOO_INIT_LLAMA=str(initial))
  if not tied:
    options["GOO_CONTEXT"] = "7"
  start = dict(options, GOO_LORA_RANK=str(rank), GOO_SAVE_STATE=str(full))
  if tied:
    start.update(GOO_LORA_TARGETS=", ".join(targets), GOO_LORA_ALPHA=str(alpha))
  actual, steps, saves = trace(command, start, paths)
  exact(actual, expected)
  assert len(steps) == len(updates) == len(saves) == 6
  worst = 0
  for index, state in enumerate(saves):
    assert state["format"] == "goo.rotary_train.lora" and "model" not in state
    assert state["updates"] == index + 1 and state["version"] == (1 if index % 3 == 2 else 2)
    assert state["settings"]["config"]["lora_targets"] == targets
    assert state["settings"]["config"]["lora_alpha"] == alpha
    assert state["adapter"]["base_sha256"] == saves[0]["adapter"]["base_sha256"]
    assert len(state["optimizer"]["state"]) == 4 * len(targets)
    torch.testing.assert_close(steps[index], updates[index], atol=2e-5, rtol=1e-5)
    torch.testing.assert_close(state["adapter"]["factors"], factors[index], atol=2e-5, rtol=1e-5)
    for name, value in state["adapter"]["factors"].items():
      worst = max(worst, float((value - factors[index][name]).abs().max()))
  trained = load(full)
  assert trained["training"]["tokens"] == 75 and trained["validation"]["tokens"] == 20
  assert trained["validation"]["correct"] == hits
  torch.testing.assert_close(trained["validation"]["loss"], loss, atol=2e-5, rtol=1e-5)
  command(dict(start, GOO_SAVE_STATE=str(stop), GOO_MAX_UPDATES="2"), paths, native=native and not tied)
  exact(load(stop), load_snapshot(saves[1]))
  lines = command(dict(options, GOO_RESUME=str(stop), GOO_SAVE_STATE=str(result)), paths,
    native=native and tied)
  assert "resuming after update 2 in epoch 1" in lines
  exact(load(result), trained)
  for i in (0, 2, 3, 4):
    torch.save(saves[i], result)
    command(dict(options, GOO_RESUME=str(result), GOO_SAVE_STATE=str(result)), paths)
    exact(load(result), trained)
  inference(api, command, initial, stop, device, False)
  inference(api, command, initial, full, device, native and tied)
  assert initial.read_bytes() == original
  print(device, "LoRA tied", tied, "6 gradient and moment checks, all restart points matched,",
    "worst factor error", worst, "checkpoint bytes", full.stat().st_size)
  return paths, initial, full, stop, options


def load_snapshot(state):
  # Normalize the optimizer's saved device tensors the same way as the command.
  output = BytesIO()
  torch.save(state, output)
  output.seek(0)
  return load(output)


def invalid(folder, command, inputs):
  paths, initial, full, stop, options = inputs
  output = folder / "keep.pt"
  output.write_bytes(b"preserve")
  bad = folder / "corrupt.pt"
  start = dict(options, GOO_SAVE_STATE=str(output), GOO_LORA_RANK="3")
  resume = dict(start, GOO_RESUME=str(stop))
  protected = {path: path.read_bytes() for path in [*paths, initial, stop, full, output]}
  for change, error in [
    (dict(GOO_LORA_RANK="-1"), "GOO_LORA_RANK"),
    (dict(GOO_LORA_RANK="0", GOO_LORA_ALPHA="2"), "positive GOO_LORA_RANK"),
    (dict(GOO_LORA_RANK="9"), "dimension"),
    (dict(GOO_LORA_ALPHA="nan"), "GOO_LORA_ALPHA"),
    (dict(GOO_LORA_ALPHA="0"), "GOO_LORA_ALPHA"),
    (dict(GOO_LORA_TARGETS="v_proj,v_proj"), "distinct"),
    (dict(GOO_LORA_TARGETS="down_proj,head"), "unknown"),
    (dict(GOO_LORA_TARGETS=""), "unknown"),
  ]:
    command(start | change, paths, error=error)
  command(dict(GOO_LORA_RANK="2"), [initial, stop], error="requires GOO_INIT_LLAMA")
  command(dict(resume, GOO_INIT_LLAMA=""), paths, error="require GOO_INIT_LLAMA")
  for name, value in [("RANK", "4"), ("RANK", "0"), ("ALPHA", "4.5"), ("TARGETS", "q_proj")]:
    key = "GOO_LORA_" + name
    command(resume | {key: value}, paths, error=key)
  for action in ["export_lora", "export_llama"]:
    command({}, [action, full, output], error="require GOO_INIT_LLAMA")
    command(options, [action, full, full], error="output separate")
  link = folder / "base-link.pt"
  link.hardlink_to(initial)
  soft = folder / "base-symlink.pt"
  soft.symlink_to(initial.resolve())
  for path in [initial, link, soft]:
    command(dict(resume, GOO_SAVE_STATE=str(path)), paths, error="initial weights separate")
    command(options, ["export_lora", full, path], error="initial weights separate")
    command(options, ["export_llama", full, path], error="initial weights separate")
    command(options, ["generate_ids", "u16le", full, paths[0], path], error="initial weights separate")
  for path in [initial, stop]:
    manifest = write_manifest(folder / "aliases.json", [paths[0], path])
    command(dict(resume, GOO_CORPUS_FORMAT="shards"), [manifest, paths[1]], error="checkpoints separate")
  wrong = load(initial)
  wrong["model"]["model.norm.weight"][0] += 1
  torch.save(wrong, bad)
  command(dict(resume, GOO_INIT_LLAMA=str(bad)), paths, error="original base")
  command(dict(options, GOO_INIT_LLAMA=str(bad)), ["export_lora", full, output], error="original base")
  wrong["config"]["max_position_embeddings"] = 2
  torch.save(wrong, bad)
  command(dict(resume, GOO_INIT_LLAMA=str(bad)), paths, error="too short")

  def fail(change, message, export=False):
    saved = load(stop)
    change(saved)
    torch.save(saved, bad)
    command(dict(resume, GOO_RESUME=str(bad)), paths, error=message)
    if export:
      command(options, ["export_lora", bad, output], error=message)

  fail(lambda s: s.update(model={}), "only adapter", True)
  fail(lambda s: s.pop("adapter"), "only adapter", True)
  fail(lambda s: s["adapter"].update(base_sha256="bad"), "original base", True)
  fail(lambda s: s["settings"].pop("initial_weights"), "adapter checkpoint settings", True)
  fail(lambda s: s["settings"]["config"].update(lora_alpha=2.0), "configuration", True)
  fail(lambda s: s["adapter"]["factors"].popitem(), "factor count", True)
  fail(lambda s: next(iter(s["adapter"]["factors"].values())).fill_(float("nan")), "factor", True)
  fail(lambda s: s["partial"].update(tokens=0), "partial progress")
  fail(lambda s: s["optimizer"]["state"].pop(0), "optimizer state")
  fail(lambda s: s["optimizer"]["state"][0]["step"].zero_(), "optimizer state")
  fail(lambda s: s["optimizer"]["state"][0]["exp_avg_sq"].fill_(-1), "optimizer state")
  fail(lambda s: s["optimizer"]["state"][0].update(exp_avg=s["optimizer"]["state"][0]["exp_avg_sq"]),
    "optimizer state")
  fail(lambda s: s["optimizer"]["state"][0].update(exp_avg=next(iter(s["adapter"]["factors"].values()))),
    "optimizer state")
  fail(lambda s: s["optimizer"]["param_groups"][0]["params"].reverse(), "optimizer state")
  fail(lambda s: s.update(cpu_rng=None), "random state")
  for path, before in protected.items():
    assert path.read_bytes() == before
  print("adapter identity, settings, factor and optimizer validation, input aliases and protected outputs passed")


def precision(folder, command, inputs):
  paths, _, _, _, options = inputs
  full, partial = folder / "bf16.pt", folder / "mixed.pt"
  env = dict(options, GOO_PRECISION="bf16", GOO_LORA_RANK="4")
  command(dict(env, GOO_SAVE_STATE=str(full)), paths)
  command(dict(env, GOO_SAVE_STATE=str(partial), GOO_MAX_UPDATES="4"), paths)
  command(dict(env, GOO_RESUME=str(partial), GOO_SAVE_STATE=str(partial)), paths)
  exact(load(full), load(partial))
  print("BF16 computation, FP32 adapters and optimizer state matched after update four")


def sizes(folder, command, api):
  paths = data(folder)
  base, full, adapted = [folder / f"large-{tag}.pt" for tag in ("base", "dense", "lora")]
  net = api.make_decoder(16384, 64, 4, 4, 128, kv_heads=2, tie_embeddings=True)
  config = dict(model_type="llama", vocab_size=16384, hidden_size=64, num_attention_heads=4,
    num_key_value_heads=2, num_hidden_layers=4, intermediate_size=128, hidden_act="silu",
    max_position_embeddings=512, tie_word_embeddings=True, rms_norm_eps=1e-5, rope_theta=10000.0)
  torch.save(dict(config=config, model=api.llama_state_dict(net)), base)
  env = dict(settings(False), GOO_INIT_LLAMA=str(base), GOO_MAX_UPDATES="1")
  command(dict(env, GOO_SAVE_STATE=str(full)), paths)
  command(dict(env, GOO_LORA_RANK="4", GOO_SAVE_STATE=str(adapted)), paths)
  state = load(adapted)
  assert len(state["optimizer"]["state"]) == 16
  assert sum(t.numel() for t in state["adapter"]["factors"].values()) == 3584
  assert adapted.stat().st_size * 100 < full.stat().st_size
  command({}, ["export_lora", full, adapted], error="adapter checkpoint")
  command(dict(env, GOO_RESUME=str(full)), paths, error="only one")
  exact(load(adapted), state)
  print("restartable checkpoint bytes after one AdamW update, dense", full.stat().st_size,
    "adapter", adapted.stat().st_size)


def check_adapters(folder, command, api, device, native):
  train(folder, command, api, device, native, False)
  inputs = train(folder, command, api, device, native, True)
  if device == "cpu" or torch.cuda.is_bf16_supported():
    precision(folder, command, inputs)
  if device == "cpu":
    invalid(folder, command, inputs)
    sizes(folder, command, api)
