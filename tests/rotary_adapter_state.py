"""Check compact rotary LoRA files, including base identity and failed loads."""

from copy import deepcopy
import hashlib
from io import BytesIO
import json
import sys
from unittest.mock import patch

import torch

from rotary_lora import exact, learnable
from rotary_transfer import model_for, rejected


def fingerprint(net):
  cfg = net.config
  options = dict(vocab_size=cfg["vocab_size"], width=cfg["width"], heads=cfg["heads"],
    kv_heads=cfg.get("kv_heads", cfg["heads"]), layers=cfg["layers"], ff_width=cfg["ff_width"],
    tie_embeddings=cfg.get("tie_embeddings", False), rms_norm_eps=cfg.get("rms_norm_eps", 1e-5),
    rope_theta=cfg.get("rope_theta", 10000.0), padding_idx=cfg.get("padding_idx", -1),
    dtype=str(net.tokens.weight.dtype), byteorder=sys.byteorder)
  digest = hashlib.sha256(json.dumps(options, sort_keys=True, separators=(",", ":")).encode("ascii"))
  for key, value in sorted(net.named_parameters()):
    if key.endswith((".lora_a", ".lora_b")):
      continue
    digest.update(key.encode("ascii"))
    digest.update(bytes(value.detach().cpu().contiguous().view(torch.uint8).flatten().tolist()))
  return digest.hexdigest()


def serialize(data):
  file = BytesIO()
  torch.save(data, file)
  file.seek(0)
  return file


def round_trip(api, loop, device, args):
  torch.manual_seed(8001)
  net = model_for(api, "cpu", True)
  base = deepcopy(net.state_dict())
  config = dict(net.config)
  api.add_lora(net, rank=3, alpha=7.0, targets=["v_proj", "q_proj", "up_proj"])
  api.move_decoder(net, device)
  ids = torch.randint(1, 37, (3, 11), device=device)
  data = [dict(input_ids=ids), dict(input_ids=ids[:, :-1])]
  optimizer = torch.optim.AdamW(learnable(net), lr=0.002)
  loop.train_epoch(net, optimizer, data)
  expected = fingerprint(net)
  with torch.inference_mode():
    state = api.lora_state_dict(net)
  assert state["base_sha256"] == expected
  assert state.keys() == {"format", "version", "base_sha256", "rank", "alpha", "targets", "factors"}
  assert state["format"] == "goo.rotary_lm.lora" and state["version"] == 1
  assert state["targets"] == net.config["lora_targets"] and state["rank"] == 3 and state["alpha"] == 7.0
  assert len(state["factors"]) == 12
  for key, tensor in state["factors"].items():
    assert not tensor.requires_grad and tensor.device.type == "cpu" and not tensor.is_inference()
    assert tensor.is_contiguous() and tensor.nbytes == tensor.untyped_storage().nbytes()
    exact(tensor, net.get_parameter(key).detach().cpu())
  with patch.object(torch.Tensor, "numpy", side_effect=RuntimeError("no NumPy support")):
    assert api.lora_state_dict(net)["base_sha256"] == expected
  if args.save:
    torch.save(state, args.save.with_suffix(".adapter.pt"))
  source = args.load.with_suffix(".adapter.pt") if args.load else serialize(state)
  saved = torch.load(source, weights_only=True, map_location="cpu")
  assert saved["base_sha256"] == state["base_sha256"]
  exact(saved["factors"], state["factors"])
  restored = api.make_decoder(**config).eval()
  restored.load_state_dict(base)
  api.move_decoder(restored, device)
  cpu_state = torch.get_rng_state()
  if device == "cuda":
    gpu_state = torch.cuda.get_rng_state()
  with torch.inference_mode(), torch.autocast(device):
    assert api.load_lora(restored, saved) is restored
  exact(cpu_state, torch.get_rng_state())
  if device == "cuda":
    exact(gpu_state, torch.cuda.get_rng_state())
  assert not restored.training and restored.config == net.config
  exact(saved["factors"], state["factors"])
  saved["targets"].clear()
  for value in saved["factors"].values():
    value.zero_()
  assert restored.config == net.config
  exact(restored.state_dict(), net.state_dict())
  with torch.no_grad():
    exact(restored(ids), net(ids))
    exact(api.generate(restored, ids, max_new_tokens=6), api.generate(net, ids, max_new_tokens=6))
    exact(api.llama_state_dict(api.merge_lora(restored)), api.llama_state_dict(api.merge_lora(net)))
  second = torch.optim.AdamW(learnable(restored))
  second.load_state_dict(deepcopy(optimizer.state_dict()))
  for model, opt in [(restored, second), (net, optimizer)]:
    loop.train_epoch(model.train(), opt, data, accumulate=2, loss_chunk_size=5)
  exact(restored.state_dict(), net.state_dict())
  exact(second.state_dict(), optimizer.state_dict())
  assert api.lora_state_dict(net)["base_sha256"] == expected
  for name, value in state["factors"].items():
    assert not torch.equal(value, net.get_parameter(name).detach().cpu())

  # A shorter training context must not pin inference to that context.
  longer = api.make_decoder(**(config | dict(max_length=256, compact_attention=True, checkpoint_blocks=True)))
  longer.load_state_dict(base)
  api.load_lora(longer, state)
  assert longer.config["max_length"] == 256 and longer.checkpoint_blocks
  exact(api.lora_state_dict(longer)["factors"], state["factors"])
  print(device, "portable LoRA file, generation, same-base export and next AdamW step matched")


def invalid_states(api, device):
  torch.manual_seed(2004)
  net = model_for(api, device, False)
  base = model_for(api, device, False)
  base.load_state_dict(net.state_dict())
  dense = deepcopy(base.state_dict())
  config = dict(base.config)
  rejected(lambda: api.lora_state_dict(base), "LoRA")
  api.add_lora(net, 3)
  state = api.lora_state_dict(net)
  rejected(lambda: api.load_lora(net, state), "already")
  hooks = {name: tuple(m._forward_hooks) for name, m in base.named_modules()}
  flags = [p.requires_grad for p in base.parameters()]
  decoder = torch.get_rng_state()

  def reject(bad, message=""):
    rejected(lambda: api.load_lora(base, bad), message)
    assert base.config == config and [p.requires_grad for p in base.parameters()] == flags
    assert hooks == {name: tuple(m._forward_hooks) for name, m in base.named_modules()}
    exact(base.state_dict(), dense)
    exact(decoder, torch.get_rng_state())

  reject(None)
  for key in state:
    reject({k: v for k, v in state.items() if k != key})
  for change in [
    dict(format="other"), dict(version=True), dict(version=2), dict(rank=0), dict(rank=True),
    dict(rank=9), dict(alpha=3), dict(alpha=0.0), dict(alpha=float("nan")), dict(alpha=float("inf")),
    dict(targets=[]), dict(targets=["head"]), dict(targets=["q_proj", "q_proj"]), dict(targets=[None]),
    dict(targets="v_proj"), dict(targets=tuple(state["targets"])), dict(base_sha256=None),
    dict(base_sha256="0" * 64), dict(extra=""), dict(factors=None), dict(factors={}),
  ]:
    reject(state | change)
  factors = state["factors"].copy()
  key, last = factors.popitem()
  earlier = state["factors"][key.replace("blocks.1", "blocks.0")]
  reject(state | dict(factors=factors))
  reject(state | dict(factors=factors | {"alien": last}))
  reject(state | dict(factors=factors | {0: last}))
  for matrix in [
    None, last.T, last[1:], last.to_sparse(), last.clone().requires_grad_(), last.double(),
    last.to("meta"), last.to(torch.int64), earlier, last * float("nan"),
    torch.zeros(last.shape[0] + 1, last.shape[1])[1:],
    torch.zeros(last.shape[0] + 1, last.shape[1])[:-1],
    torch.zeros(last.shape[1], last.shape[0]).T, torch._neg_view(last),
  ]:
    reject(state | dict(factors=factors | {key: matrix}), key)
  for changes in [dict(rope_theta=10000.0), dict(rms_norm_eps=1e-5), dict(padding_idx=-1),
      dict(tie_embeddings=True)]:
    wrong = api.make_decoder(**(config | changes))
    wrong.load_state_dict(dense)
    rejected(lambda: api.load_lora(wrong, state), "original base")
  with torch.no_grad():
    value = base.norm.weight[0]
    value.copy_(value.nextafter(value + 1))
    rejected(lambda: api.load_lora(base, state), "original base")
    value.fill_(float("inf"))
    rejected(lambda: api.load_lora(base, state), "nonfinite")
    base.load_state_dict(dense)
    base.head.weight = base.tokens.weight
    rejected(lambda: api.load_lora(base, state), "alias")
    net.blocks[-1].v_proj.lora_b[0, 0] = float("nan")
    rejected(lambda: api.lora_state_dict(net), key)


def sizes(api):
  torch.manual_seed(191)
  net = api.make_decoder(16384, 64, 4, 4, 128, kv_heads=2, tie_embeddings=True, lora_rank=4)
  data = api.lora_state_dict(net)
  assert sum(t.nbytes for t in data["factors"].values()) == 14336
  small = serialize(data).getbuffer().nbytes
  full = serialize(dict(config=net.config, weights=net.state_dict())).getbuffer().nbytes
  assert small * 100 < full
  print("serialized rotary adapter and full model bytes", small, full)


def check_adapter_state(api, loop, device, args):
  round_trip(api, loop, device, args)
  invalid_states(api, device)
  sizes(api)
  for dtype in [torch.float64, torch.bfloat16, torch.float16]:
    net = api.make_decoder(37, lora_rank=2).to(dtype)
    api.move_decoder(net, device)
    dense = api.make_decoder(37).to(dtype)
    dense.load_state_dict({k: v for k, v in net.state_dict().items() if not k.endswith(("lora_a", "lora_b"))})
    state = api.lora_state_dict(net)
    assert state["base_sha256"] == fingerprint(net)
    api.load_lora(dense, state)
    exact(api.lora_state_dict(dense)["factors"], state["factors"])
