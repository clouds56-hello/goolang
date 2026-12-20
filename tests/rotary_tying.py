"""Confirm two gradient paths feed one vocabulary parameter and one optimizer slot."""

from io import BytesIO

import torch
from torch import nn

from rotary_reference import Reference


def check_weights(model, tied):
  matrix = model.head.weight
  assert isinstance(matrix, nn.Parameter)
  assert (model.tokens.weight is matrix) == tied
  assert sum(p is matrix for p in model.parameters()) == 1
  state = model.state_dict()
  assert len(state) == len(list(model.parameters())) + int(tied)
  assert (state["tokens.weight"].data_ptr() == state["head.weight"].data_ptr()) == tied
  assert model.config.get("tie_embeddings") is (True if tied else None)


def storage(api, device, tied):
  torch.manual_seed(105)
  model = api.make_decoder(16384, tie_embeddings=tied)
  check_weights(model, tied)
  assert api.move_decoder(model, device) is model
  check_weights(model, tied)
  optimizer = torch.optim.AdamW(model.parameters())
  ids = torch.arange(16, device=device).reshape(2, 8)
  model(ids, None).square().mean().backward()
  optimizer.step()
  assert len(optimizer.state) == len(list(model.parameters()))
  weights = sum(p.numel() for p in model.parameters())
  moments = sum(entry[key].nbytes for entry in optimizer.state.values()
    for key in ("exp_avg", "exp_avg_sq"))
  assert moments == 2 * weights * 4
  file = BytesIO()
  torch.save(dict(config=model.config, model=model.state_dict(), optimizer=optimizer.state_dict()), file)
  size = file.tell()
  file.seek(0)
  data = torch.load(file, weights_only=True, map_location="cpu")
  with torch.device("meta"):
    restored = api.make_decoder(**data["config"])
  restored.load_state_dict(data["model"], assign=True)
  api.move_decoder(restored, device)
  check_weights(restored, tied)
  other = torch.optim.AdamW(restored.parameters())
  other.load_state_dict(data["optimizer"])
  torch.testing.assert_close(other.state_dict(), optimizer.state_dict(), rtol=0, atol=0)
  torch.testing.assert_close(restored(ids, None), model(ids, None), rtol=0, atol=0)
  api.move_decoder(restored, "cpu")
  check_weights(restored, tied)
  print(device, "tied", tied, "parameters", weights, "moment bytes", moments, "file bytes", size)
  return weights, moments, size


def check_tying(api, device):
  plain = storage(api, device, False)
  shared = storage(api, device, True)
  matrix = 16384 * 64
  assert plain[0] - shared[0] == matrix and plain[1] - shared[1] == 8 * matrix
  assert plain[2] - shared[2] >= matrix * 12

  torch.manual_seed(104)
  options = dict(vocab_size=43, width=24, heads=4, layers=2, ff_width=37, max_length=12, kv_heads=2)
  model = api.make_decoder(**options, checkpoint_blocks=True, tie_embeddings=True).double()
  api.move_decoder(model, device)
  check_weights(model, True)
  separate = Reference(**options).to(device, torch.float64)
  separate.load_state_dict(model.state_dict())
  assert separate.tokens.weight is not separate.head.weight
  ids = torch.arange(24, device=device).reshape(2, 12) % 11
  mask = ids % 7 != 0
  for net in [model, separate]:
    logits = net(ids, mask)
    logits.square().sum().backward()
  left, right = separate.tokens.weight.grad, separate.head.weight.grad
  assert left.norm() > 0 and right.norm() > 0
  torch.testing.assert_close(model.tokens.weight.grad, left + right, rtol=1e-10, atol=1e-10)

  # Some conversions create two Parameter objects over the very same
  # memory. Their gradients would still be accumulated independently.
  model.tokens.weight = nn.Parameter(model.head.weight.detach())
  assert model.tokens.weight.data_ptr() == model.head.weight.data_ptr()
  for call in [lambda: model(ids, mask), lambda: model.forward_hidden(ids, mask),
      lambda: api.generate(model, ids, max_new_tokens=2)]:
    try:
      call()
    except ValueError as error:
      assert "move_decoder" in str(error)
    else:
      raise AssertionError("accepted separate vocabulary parameters")
  api.move_decoder(model, device)
  check_weights(model, True)
  torch.testing.assert_close(model(ids, mask), separate(ids, mask), rtol=1e-10, atol=1e-10)
