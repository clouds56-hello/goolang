"""Independent, unpadded decoding checks for both rotary_lm hosts."""

from copy import deepcopy
import gc
from pathlib import Path
from unittest.mock import patch
import weakref

import torch
from torch.nn import functional

from rotary_reference import Reference


@torch.no_grad()
def oracle(control, ids, mask, count, limit):
  # Fully recompute each unpadded sequence, including after evictions.
  active = torch.ones_like(ids, dtype=torch.bool) if mask is None else mask.bool()
  rows = [row[keep] for row, keep in zip(ids, active, strict=True)]
  logits, generated = [], []
  for _ in range(count):
    scores = torch.stack([control(row[None, -limit:], None)[0, -1] for row in rows])
    logits.append(scores)
    tokens = scores.argmax(1)
    generated.append(tokens)
    rows = [torch.cat([row, token.view(1)]) for row, token in zip(rows, tokens, strict=True)]
  return logits, torch.cat([ids, torch.stack(generated, dim=1)], dim=1)


def states(device):
  states = [torch.get_rng_state()]
  if device == "cuda":
    states.append(torch.cuda.get_rng_state())
  return states


def compare(api, model, control, ids, mask, count):
  limit = model.config["max_length"]
  expected, result = oracle(control, ids, mask, count, limit)
  before = ids.clone(), None if mask is None else mask.clone()
  length = ids.size(1)
  layers = len(model.blocks)
  heads = model.config["heads"]
  kv_heads = model.config.get("kv_heads", heads)
  capacity = min(limit, length + count - 1)
  worst = 0
  for cached in (False, True):
    logits, widths, buffers = [], [], []
    attention = functional.scaled_dot_product_attention

    def watch(module, args, output):
      assert not torch.is_grad_enabled() and not module.training
      logits.append(output.detach().clone())

    def record(query, key, value, **kwargs):
      assert query.size(1) == heads and key.size(1) == value.size(1) == kv_heads
      if kv_heads < heads:
        assert kwargs["enable_gqa"] is True
      else:
        assert "enable_gqa" not in kwargs
      widths.append((query.size(2), key.size(2)))
      if key.size(2) > query.size(2):
        assert not kwargs.get("is_causal", False)
        for tensor in key, value:
          store = tensor.untyped_storage()
          buffers.append((store.data_ptr(), store.nbytes(), weakref.ref(tensor)))
      return attention(query, key, value, **kwargs)

    with model.head.register_forward_hook(watch):
      with patch.object(functional, "scaled_dot_product_attention", record):
        output = api.generate(model=model, input_ids=ids, attention_mask=mask,
          max_new_tokens=count, use_cache=cached)
    assert output.device == ids.device and output.dtype == ids.dtype
    assert output.data_ptr() != ids.data_ptr() and torch.equal(output, result), (output, result)
    assert torch.equal(before[0], ids)
    if mask is not None:
      assert torch.equal(before[1], mask)
    for actual, target in zip(logits, expected, strict=True):
      tol = 5e-6 if target.dtype == torch.float32 else 1e-11
      torch.testing.assert_close(actual, target, rtol=tol, atol=tol)
      worst = max(worst, float((actual - target).abs().max()))
    shapes = []
    for i in range(count):
      end = length + i
      visible = min(end, limit)
      query = 1 if cached and i and end <= limit else visible
      shapes.extend([(query, visible)] * layers)
    assert widths == shapes, (widths, shapes)
    # Every layer uses the same 2 buffers on every incremental call.
    if cached and capacity > length:
      key_width = model.config["width"] // heads * kv_heads
      size = ids.size(0) * key_width * capacity * model.head.weight.element_size()
      addresses = [ptr for ptr, _, _ in buffers]
      assert len(set(addresses)) == 2 * layers
      assert addresses == addresses[:2 * layers] * (capacity - length)
      assert all(nbytes == size for _, nbytes, _ in buffers)
      gc.collect()
      assert all(ref() is None for _, _, ref in buffers)
    else:
      assert not buffers
  return worst


def parity(api, device, dtype, heads=3, kv_heads=0):
  torch.manual_seed(19)
  model = api.make_decoder(47, 24, heads, 2, 41, 10, kv_heads=kv_heads).to(device, dtype)
  control = Reference(**model.config).to(device, dtype)
  control.load_state_dict(model.state_dict())
  ids = torch.randint(0, 47, (4, 12), device=device)[:, ::2]
  mask = torch.tensor([
    [0, 0, 0, 0, 0, 1],
    [1, 1, 1, 1, 1, 1],
    [1, 1, 1, 0, 0, 0],
    [0, 1, 0, 1, 1, 0],
  ], device=device)
  cases = [
    (ids, mask, 10), (ids, mask.bool(), 1), (ids, mask.int(), 4),
    (ids, None, 6), (ids[:, :1], None, 2), (ids.repeat(1, 2)[:, :10], None, 4),
  ]
  worst = max(compare(api, model, control, *case) for case in cases)
  # An unrelated request must not carry previous attention state.
  assert compare(api, model, control, *cases[0]) <= worst

  with torch.no_grad():
    model.head.weight.zero_()
  assert not api.generate(model, ids, max_new_tokens=3)[:, -3:].any()
  print(device, dtype, heads, "query", kv_heads or heads, "KV heads, padding, cache and evictions matched", worst)


def validation(api, device):
  model = api.make_decoder(13, width=8, heads=2, layers=1, max_length=5).to(device)
  ids = torch.arange(6, device=device).view(2, 3)
  mask = torch.ones_like(ids)
  for value, flags, count in [
    (ids, mask * 0, 2), (ids, ids > 3, 0), (ids, mask, -1), (ids, None, 2**31),
    (ids.float(), None, 2), (ids[0], None, 2), (ids, mask.float(), 2),
    (ids, mask[:, :2], 2), (ids, mask * 2, 2), (ids - 1, ids != 0, 2),
    (ids[:, :0], None, 2), (ids.repeat(1, 2), mask.repeat(1, 2), 2),
    (ids, mask.to("meta"), 2), (ids, mask.to_sparse(), 2),
  ]:
    try:
      api.generate(model, value, flags, count)
    except ValueError:
      continue
    raise AssertionError((value, flags, count))
  for opts in [dict(use_cache=1), dict(max_new_tokens=True)]:
    try:
      api.generate(model, ids, **opts)
    except TypeError:
      continue
    raise AssertionError(opts)
  zero = api.generate(model, ids, mask, max_new_tokens=0)
  assert torch.equal(ids, zero) and zero.data_ptr() != ids.data_ptr()
  assert api.generate(model, ids).shape == (2, 35)


def restore(api, device):
  model = api.make_decoder(17, 16, 2, 2, 19, 9).to(device)
  peer = api.make_decoder(**model.config).to(device)
  peer.load_state_dict(model.state_dict())
  for net in (model, peer):
    net.train()
    net.blocks[0].eval()
    net.head.weight.grad = torch.ones_like(net.head.weight)
  ids = torch.arange(6, device=device).view(2, 3)
  expected = deepcopy(model.state_dict())
  flags = [part.training for part in model.modules()]
  rng = states(device)
  error = RuntimeError("stop generation")

  def check():
    assert torch.is_grad_enabled() and torch.is_autocast_enabled(device)
    assert flags == [part.training for part in model.modules()]
    torch.testing.assert_close(states(device), rng, rtol=0, atol=0)
    torch.testing.assert_close(expected, model.state_dict(), rtol=0, atol=0)
    for left, right in zip(model.parameters(), peer.parameters(), strict=True):
      torch.testing.assert_close(left.grad, right.grad, rtol=0, atol=0)

  def interrupt(*args):
    torch.rand(1)
    torch.rand(1, device=device)
    raise error

  def inspect(module, args, output):
    assert output.dtype == torch.float32
    assert not torch.is_autocast_enabled(device) and not torch.is_grad_enabled()
    assert all(not part.training for part in model.modules())
    torch.rand(1, device=device)

  precision = torch.float16 if device == "cuda" else torch.bfloat16
  with torch.autocast(device, dtype=precision):
    for cached in (False, True):
      with model.head.register_forward_hook(inspect):
        api.generate(model, ids, max_new_tokens=4, use_cache=cached)
      check()
      for context in [
        lambda: patch.object(model.head, "train", interrupt),
        lambda: model.blocks[-1].k_proj.register_forward_hook(interrupt),
      ]:
        try:
          with context():
            api.generate(model, ids, max_new_tokens=4, use_cache=cached)
        except RuntimeError as exc:
          assert exc is error
        else:
          raise AssertionError("expected an interruption")
        check()

  for net in (model, peer):
    loss = net(ids, None).square().mean()
    loss.backward()
    torch.optim.AdamW(net.parameters()).step()
  torch.testing.assert_close(model.state_dict(), peer.state_dict(), rtol=0, atol=0)
  print(device, "mixed modes, gradients, RNG and training after generation matched")


def cache_memory(api, device):
  # Match the longest two-row request in workloads/generation_profile.
  length, count = 1024, 32
  columns = torch.arange(length, device=device)
  mask = columns >= torch.tensor([0, length // 2], device=device)[:, None]
  attention = functional.scaled_dot_product_attention
  for kv_heads in [4, 2, 1]:
    torch.manual_seed(42)
    model = api.make_decoder(256, 64, 4, 4, 128, 1056, kv_heads=kv_heads).to(device)
    ids = torch.randint(256, (2, length), device=device)
    seen = {}

    def measure(query, key, value, **kwargs):
      if query.size(2) == 1:
        assert key.size(1) == value.size(1) == kv_heads
        for tensor in key, value:
          store = tensor.untyped_storage()
          seen[store.data_ptr()] = store.nbytes()
      return attention(query, key, value, **kwargs)

    with patch.object(functional, "scaled_dot_product_attention", measure):
      result = api.generate(model, ids, mask, count)
    assert result.shape == (2, length + count)
    assert len(seen) == 8
    size = 2 * 4 * 2 * (length + count - 1) * kv_heads * 16 * 4
    assert sum(seen.values()) == size, seen
    print(device, kv_heads, "KV heads at prompt width", length, "actual cache bytes", size)


def verify(api, device):
  rfc = Path(__file__).resolve().parent.parent / "rfcs/0223-rotary-generation.md"
  example = rfc.read_text(encoding="utf-8").split("```python\n")[1].split("```")[0]
  exec(compile(example, str(rfc), "exec"), {})
  validation(api, device)
  restore(api, device)
  cache_memory(api, device)
  parity(api, device, torch.float64)
  parity(api, device, torch.float32)
  parity(api, device, torch.float64, heads=3, kv_heads=1)
  parity(api, device, torch.float32, heads=4, kv_heads=2)
