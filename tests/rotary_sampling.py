"""Draw from an independent row-wise model using a local PyTorch generator."""

import torch

from rotary_reference import Reference
from rotary_generation import states


@torch.no_grad()
def sample(control, ids, mask, limit, max_new_tokens, temperature=0.0, top_k=0, seed=42, stop_id=-1):
  valid = torch.ones_like(ids, dtype=torch.bool) if mask is None else mask.bool()
  rows = [row[keep] for row, keep in zip(ids, valid, strict=True)]
  rng = torch.Generator(device=ids.device).manual_seed(seed)
  done = torch.zeros(len(rows), dtype=torch.bool, device=ids.device)
  result = ids.clone()
  for _ in range(max_new_tokens):
    scores = torch.stack([control(row[-limit:].view(1, -1), None)[0, -1] for row in rows])
    if temperature == 0 or top_k == 1:
      token = scores.argmax(dim=1)
    else:
      if top_k:
        scores, order = torch.topk(scores, top_k)
      scores = scores.to(torch.float64)
      probs = torch.softmax((scores - scores.max(dim=1, keepdim=True).values) / temperature, dim=1)
      token = torch.multinomial(probs, 1, generator=rng)
      if top_k:
        token = order.gather(1, token)
      token = token.flatten()
    token = token.masked_fill(done, stop_id)
    done |= token == stop_id
    result = torch.cat([result, token[:, None]], dim=1)
    if done.all():
      break
    rows = [torch.cat([r, t.view(1)]) for r, t in zip(rows, token, strict=True)]
  return result


def verify(api, device):
  torch.manual_seed(13)
  model = api.make_decoder(23, 16, 2, 2, 21, 8).to(device)
  control = Reference(**model.config).to(device)
  control.load_state_dict(model.state_dict())
  ids = torch.tensor([[0, 0, 7], [4, 12, 9], [11, 17, 0]], device=device)
  mask = ids != 0
  initial = states(device)
  for temp, k, seed, stop in [
    (0.0, 0, 42, -1), (0.75, 0, 73, 10), (1.3, 6, 32, -1),
    (0.7, 23, 42, 8), (1e-300, 0, 5, -1), (0.5, 1, 2**63 - 1, -1),
  ]:
    options = dict(max_new_tokens=12, temperature=temp, top_k=k, seed=seed, stop_id=stop)
    expected = sample(control, ids, mask, 8, **options)
    for cached in (False, True, True):
      out = api.generate(model, ids, mask, use_cache=cached, **options)
      assert torch.equal(out, expected), (options, cached, out, expected)
      torch.testing.assert_close(states(device), initial, rtol=0, atol=0)
  for options in [
    dict(top_k=24), dict(top_k=-1), dict(seed=-1), dict(seed=2**63),
    dict(temperature=-0.5), dict(temperature=float("nan")), dict(temperature=float("inf")),
    dict(stop_id=-2), dict(stop_id=23),
  ]:
    try:
      api.generate(model, ids, mask, max_new_tokens=0, **options)
    except ValueError:
      continue
    raise AssertionError(options)
  # Use equal logits so different rows finish at predictable, unequal steps.
  flat = api.make_decoder(3, 8, 2, 1, 11, 4).to(device)
  with torch.no_grad():
    flat.head.weight.zero_()
  control = Reference(**flat.config).to(device)
  control.load_state_dict(flat.state_dict())
  start = torch.ones((6, 2), dtype=torch.long, device=device)
  options = dict(max_new_tokens=48, stop_id=1, temperature=1.0, seed=13)
  expected = sample(control, start, None, 4, **options)
  finish = (expected[:, 2:] == 1).int().argmax(1)
  assert finish.unique().numel() > 1 and expected.size(1) < 50
  for cache in (True, False):
    result = api.generate(flat, start, use_cache=cache, **options)
    assert torch.equal(result, expected) and (result[:, -1] == 1).all()
    assert result.untyped_storage().nbytes() == result.numel() * result.element_size()
  print(device, "sampling and fixed seeds matched, stop steps", (finish + 1).tolist())
