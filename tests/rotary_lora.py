"""Check low-rank training with a separate dense-matrix implementation."""

from copy import deepcopy
import gc
from io import BytesIO
import math
import weakref

import torch
from torch import nn
from torch.nn import functional

from rotary_reference import Reference
from rotary_transfer import config_for, model_for, rejected


class Combined(nn.Module):
  def __init__(self, weight, rank, scale):
    super().__init__()
    self.weight = weight
    self.lora_a = nn.Parameter(weight.new_empty(rank, weight.shape[1]))
    self.lora_b = nn.Parameter(weight.new_empty(weight.shape[0], rank))
    self.scale = scale

  def forward(self, x):
    return functional.linear(x, self.weight + (self.lora_b @ self.lora_a) * self.scale)


def learnable(net):
  return [p for p in net.parameters() if p.requires_grad]


def exact(a, b):
  torch.testing.assert_close(a, b, atol=0, rtol=0)


def fresh(api, arch, device, dtype, compact):
  original = model_for(api, "cpu", arch["tie_word_embeddings"])
  loaded = api.from_llama(arch, api.llama_state_dict(original),
    compact_attention=compact, checkpoint_blocks=compact)
  return api.move_decoder(loaded.to(dtype), device)


def train(api, loop, device, data, objective, dtype, compact):
  torch.manual_seed(86)
  targets = ["q_proj", "v_proj"] if not compact else [
    "down_proj", "k_proj", "up_proj", "gate_proj", "out_proj", "v_proj", "q_proj"]
  rank, alpha = 3, 5.0
  config = config_for(compact)
  net = fresh(api, config, device, dtype, compact)
  base = deepcopy(net.state_dict())
  params = dict(net.named_parameters())
  expected = Reference(**net.config).to(device, dtype).requires_grad_(False)
  if compact:
    expected.tokens.weight = expected.head.weight
  for block in expected.blocks:
    for name in targets:
      setattr(block, name, Combined(getattr(block, name).weight, rank, alpha / rank))
  ids, mask = data[0]["input_ids"], data[0]["attention_mask"]
  with torch.no_grad():
    before = net(ids, mask)
  with torch.inference_mode():
    assert api.add_lora(net, rank, alpha, targets) is net
  with torch.no_grad():
    exact(net(ids, mask), before)
  for name, p in params.items():
    assert net.get_parameter(name) is p and not p.requires_grad
  assert net.config["lora_targets"] == targets
  assert len(learnable(net)) == 4 * len(targets)
  for block in net.blocks:
    for name in targets:
      layer = getattr(block, name)
      a, b = layer.lora_a, layer.lora_b
      assert a.shape == (rank, layer.in_features) and b.shape == (layer.out_features, rank)
      assert a.dtype == b.dtype == dtype and a.device == b.device == ids.device
      assert not a.is_inference() and not b.is_inference()
      assert 0 < float(a.detach().abs().max()) <= 1 / math.sqrt(layer.in_features)
      assert torch.count_nonzero(b) == 0
  expected.load_state_dict(net.state_dict())
  opts = dict(lr=0.002, eps=1e-5)
  optimizer = torch.optim.AdamW(learnable(net), **opts)
  other = torch.optim.AdamW(learnable(expected), **opts)
  close = dict(atol=2e-11, rtol=2e-10) if dtype == torch.float64 else dict(atol=4e-6, rtol=4e-5)
  errors = []

  def compare(report):
    start = len(errors) * 2
    other.zero_grad(set_to_none=True)
    losses, count = zip(*(objective(batch, expected) for batch in data[start:start + 2]))
    loss = sum(losses) / sum(count)
    loss.backward()
    assert report["tokens"] == sum(count)
    torch.testing.assert_close(report["loss"], loss.item(), **close)
    for name, p in net.named_parameters():
      if name in params:
        assert p.grad is None and p not in optimizer.state
        exact(p.detach(), base[name])
      else:
        assert p.grad is not None and p in optimizer.state
        torch.testing.assert_close(p.grad, expected.get_parameter(name).grad, **close)
        if not errors and name.endswith("lora_a"):
          assert torch.count_nonzero(p.grad) == 0
    assert net.blocks[0].v_proj.lora_b.grad.norm() > 0
    if errors:
      assert net.blocks[0].v_proj.lora_a.grad.norm() > 0
    other.step()
    torch.testing.assert_close(net.state_dict(), expected.state_dict(), **close)
    torch.testing.assert_close(optimizer.state_dict(), other.state_dict(), **close)
    with torch.no_grad():
      actual, reference = net(ids, mask), expected(ids, mask)
      torch.testing.assert_close(actual, reference, **close)
      errors.append((actual - reference).abs().max().item())

  stats = loop.train_epoch(net, optimizer, data, accumulate=2, on_update=compare,
    loss_chunk_size=7 if compact else 0)
  assert stats["updates"] == len(errors) == 3
  assert all(p.grad is None for p in net.parameters())
  print(device, dtype, "LoRA on", len(targets), "projections per block, worst logit error", max(errors))
  return net, optimizer, expected, config, close


def greedy(net, ids, mask):
  for _ in range(6):
    logits = net(ids, mask)
    last = torch.arange(mask.size(1), device=ids.device).expand_as(mask).masked_fill(mask == 0, -1)
    rows = torch.arange(len(ids), device=ids.device)
    predicted = logits[rows, last.max(1).values].argmax(-1, keepdim=True)
    ids = torch.cat((ids, predicted), 1)
    mask = torch.cat((mask, torch.ones_like(predicted)), 1)
  return ids


def check_merge(api, device, state, prompt):
  net, optimizer, expected, config, close = state
  ids, mask = prompt["input_ids"], prompt["attention_mask"]
  net.train(not net.config.get("tie_embeddings", False))
  net(ids, mask).square().mean().backward()
  gradients = [p.grad.clone() for p in learnable(net)]
  original = deepcopy((net.config, net.state_dict(), optimizer.state_dict()))
  rng = torch.random.get_rng_state()
  if device == "cuda":
    gpu_rng = torch.cuda.get_rng_state()
  with torch.inference_mode(), torch.autocast(device):
    plain = api.merge_lora(net)
  exact(torch.random.get_rng_state(), rng)
  if device == "cuda":
    exact(torch.cuda.get_rng_state(), gpu_rng)
  assert plain.training == net.training and plain.checkpoint_blocks == net.checkpoint_blocks
  assert (plain.head.weight is plain.tokens.weight) == config["tie_word_embeddings"]
  assert plain.config == {k: v for k, v in net.config.items() if not k.startswith("lora_")}
  pointers = {p.untyped_storage().data_ptr() for p in net.parameters()}
  for name, p in plain.named_parameters():
    assert p.requires_grad and not p.is_inference() and p.grad is None
    assert p.untyped_storage().data_ptr() not in pointers
    source = net.get_parameter(name)
    assert p.dtype == source.dtype and p.device == source.device
    layer = net.get_submodule(name.removesuffix(".weight"))
    if hasattr(layer, "lora_a"):
      delta = (layer.lora_b @ layer.lora_a) * (5 / 3)
      torch.testing.assert_close(p, source + delta, **close)
    else:
      exact(p, source)
  with torch.no_grad():
    torch.testing.assert_close(plain(ids, mask), expected(ids, mask), **close)
    continuation = greedy(expected, ids, mask)
    for candidate in (net, plain):
      for cache in (True, False):
        exact(api.generate(candidate, ids, mask, max_new_tokens=6, use_cache=cache), continuation)
    if plain.tokens.weight.dtype == torch.float32:
      imported = api.from_llama(config, api.llama_state_dict(plain))
      torch.testing.assert_close(imported(ids, mask), plain(ids, mask), **close)
    plain.tokens.weight.zero_()
  assert net.config == original[0]
  exact(net.state_dict(), original[1])
  exact(optimizer.state_dict(), original[2])
  exact([p.grad for p in learnable(net)], gradients)
  optimizer.zero_grad(set_to_none=True)


def check_reload(api, loop, device, state, data, args):
  net, opt = state[:2]
  record = dict(config=net.config, weights=net.state_dict(), optimizer=opt.state_dict())
  target = BytesIO()
  torch.save(record, target)
  target.seek(0)
  saved = torch.load(target, weights_only=True)
  if args.load:
    transferred = torch.load(args.load.with_suffix(".lora.pt"), weights_only=True)
    assert transferred["config"] == record["config"]
    exact(transferred["weights"], record["weights"])
    exact(transferred["optimizer"], record["optimizer"])
    saved = transferred
  if args.save:
    torch.save(record, args.save.with_suffix(".lora.pt"))
  with torch.device("meta"):
    restored = api.make_decoder(**saved["config"], checkpoint_blocks=True)
  restored.load_state_dict(saved["weights"], assign=True)
  api.move_decoder(restored, device)
  assert restored.head.weight is restored.tokens.weight
  other = torch.optim.AdamW(learnable(restored))
  other.load_state_dict(saved["optimizer"])
  for model, optimizer in ((net, opt), (restored, other)):
    loop.train_epoch(model.train(), optimizer, data[:2], accumulate=2, loss_chunk_size=7)
  exact(restored.state_dict(), net.state_dict())
  exact(other.state_dict(), opt.state_dict())
  assert all(s["step"] == 4 for s in other.state.values())
  projection = restored.blocks[0].v_proj
  x = torch.randn((5, projection.in_features), device=device)
  exact(projection(x), projection(input=x))
  factor = weakref.ref(projection.lora_a)
  del projection, restored, other, model, optimizer
  gc.collect()
  assert factor() is None


def invalid_options(api, device):
  net = model_for(api, device, True)
  original = deepcopy(net.state_dict())
  rejected(lambda: api.merge_lora(net), "with LoRA")
  for changes, reason in [
    (dict(rank=0), "positive"), (dict(rank=-1), "positive"), (dict(rank=9), "v_proj"),
    (dict(rank=2, alpha=0.0), "scale"), (dict(rank=2, alpha=-1.0), "scale"),
    (dict(rank=2, alpha=float("inf")), "scale"), (dict(rank=2, alpha=float("nan")), "scale"),
    (dict(rank=2, targets=[]), "nonempty"), (dict(rank=2, targets=["q_proj", "q_proj"]), "distinct"),
    (dict(rank=1, targets=["q_proj", "head"]), "head"),
  ]:
    rejected(lambda: api.add_lora(net, **changes), reason)
  rejected(lambda: api.make_decoder(14, lora_alpha=3.0), "lora_rank")
  rejected(lambda: api.make_decoder(14, lora_targets=["v_proj"]), "lora_rank")
  for options in [dict(rank=True), dict(rank=1, targets=[42]), dict(rank=1, targets="q_proj")]:
    try:
      api.add_lora(net, **options)
    except TypeError:
      continue
    raise AssertionError("expected a type error")
  net.norm.weight.grad = torch.zeros_like(net.norm.weight)
  rejected(lambda: api.add_lora(net, 2), "clear gradients")
  net.zero_grad(set_to_none=True)
  net.blocks[-1].v_proj.lora_a = None
  rejected(lambda: api.add_lora(net, 2), "plain linear")
  del net.blocks[-1].v_proj.lora_a
  assert all(p.requires_grad for p in net.parameters())
  assert "lora_rank" not in net.config
  exact(net.state_dict(), original)
  api.add_lora(net, 2)
  assert net.config["lora_alpha"] == 2.0
  assert net.config["lora_targets"] == ["q_proj", "v_proj"]
  rejected(lambda: api.add_lora(net, 2), "already")
  rejected(lambda: api.llama_state_dict(net), "merge_lora")
  net.config["lora_alpha"] = 3.0
  rejected(lambda: api.merge_lora(net), "scale")
  net.config["lora_alpha"] = 2.0
  layer = net.blocks[-1].v_proj
  b = layer.lora_b
  for bad in (b[:, :1], b.double(), b.to("meta")):
    layer.lora_b = nn.Parameter(bad)
    rejected(lambda: api.merge_lora(net), "factors")
  layer.lora_b = b
  with torch.no_grad():
    b[1, 1] = float("inf")
    rejected(lambda: api.merge_lora(net), "nonfinite")
    b.zero_()
  exact(api.merge_lora(net).state_dict(), original)
  with torch.device("meta"):
    shell = api.make_decoder(**net.config)
  rejected(lambda: api.merge_lora(shell), "load")
  with torch.inference_mode():
    inference = model_for(api, device, False)
    rejected(lambda: api.add_lora(inference, 2), "training parameters")


def precision(api, device):
  for dtype in (torch.float16, torch.bfloat16):
    if device == "cuda" and dtype == torch.bfloat16 and not torch.cuda.is_bf16_supported():
      continue
    net = api.make_decoder(31, lora_rank=3, lora_targets=["up_proj"], lora_alpha=6.0)
    api.move_decoder(net.to(dtype), device)
    layer = net.blocks[0].up_proj
    with torch.no_grad(), torch.autocast(device):
      layer.lora_b.normal_()
      plain = api.merge_lora(net)
      with torch.autocast(device, enabled=False):
        expected = torch.addmm(layer.weight.float(), layer.lora_b.float(), layer.lora_a.float(), alpha=2.0)
      exact(plain.blocks[0].up_proj.weight, expected.to(dtype))
      layer.lora_a.fill_(1)
      layer.lora_b.fill_(torch.finfo(dtype).max)
      rejected(lambda: api.merge_lora(net), "nonfinite")


def moment_bytes(api, loop, device):
  def measure(rank):
    torch.manual_seed(161)
    net = api.make_decoder(16384, 64, 4, 4, 128, kv_heads=2, tie_embeddings=True, lora_rank=rank)
    api.move_decoder(net, device)
    params = learnable(net)
    optimizer = torch.optim.AdamW(params)
    row = dict(input_ids=torch.arange(16, device=device).view(2, 8))
    assert loop.train_epoch(net, optimizer, [row])["updates"] == 1
    assert set(optimizer.state) == set(params)
    size = sum(s[k].nbytes for s in optimizer.state.values() for k in ("exp_avg", "exp_avg_sq"))
    return sum(p.numel() for p in params), size

  full, adapted = measure(0), measure(4)
  assert adapted[0] == 4 * 4 * (64 + 64 + 64 + 32) < full[0]
  assert all(size == 8 * count for count, size in (full, adapted))
  print(device, "trainable elements and AdamW moment bytes, full", full, "LoRA", adapted)


def check_lora(api, loop, device, data, objective, args):
  invalid_options(api, device)
  precision(api, device)
  moment_bytes(api, loop, device)
  for dtype, compact in ((torch.float64, False), (torch.float32, True)):
    state = train(api, loop, device, data, objective, dtype, compact)
    check_merge(api, device, state, data[-1])
    if compact:
      check_reload(api, loop, device, state, data, args)
