"""Check both weight directions using only the rotary wheel and PyTorch."""

from copy import deepcopy
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from unittest.mock import patch

import torch


def rejected(call, message):
  try:
    call()
  except ValueError as error:
    assert message in str(error), (message, str(error))
    return
  raise AssertionError(f"missing ValueError for {message}")


def config_for(tied):
  return dict(model_type="llama", vocab_size=37, hidden_size=24, num_attention_heads=3,
    num_key_value_heads=1, num_hidden_layers=2, intermediate_size=33, hidden_act="silu",
    max_position_embeddings=128, tie_word_embeddings=tied, pad_token_id=7,
    rms_norm_eps=0.000003, rope_theta=50000)


def model_for(api, device, tied):
  net = api.make_decoder(37, width=24, heads=3, layers=2, ff_width=33, max_length=128,
    kv_heads=1, tie_embeddings=tied, padding_idx=7, rms_norm_eps=0.000003, rope_theta=50000.0)
  return api.move_decoder(net, device)


def invalid_options(api, config, weights):
  for changes, reason in [
    (dict(model_type="other"), "Llama"), (dict(vocab_size=1, pad_token_id=None), "vocab_size"),
    (dict(hidden_size=0), "hidden_size"), (dict(hidden_size=True), "hidden_size"),
    (dict(hidden_size=27), "even"), (dict(num_attention_heads=5), "even"),
    (dict(num_key_value_heads=2), "divisor"), (dict(num_key_value_heads=0), "num_key_value_heads"),
    (dict(head_dim=6), "head_dim"), (dict(intermediate_size=2.0), "intermediate_size"),
    (dict(num_hidden_layers=-1), "num_hidden_layers"),
    (dict(max_position_embeddings=0), "max_position_embeddings"),
    (dict(hidden_act="relu"), "SiLU"), (dict(attention_bias=True), "bias"),
    (dict(mlp_bias=True), "bias"), (dict(attention_dropout=0.1), "dropout"),
    (dict(sliding_window=4), "causal"), (dict(layer_types=["full_attention"]), "causal"),
    (dict(quantization_config={}), "dense"), (dict(is_encoder_decoder=True), "causal"),
    (dict(is_causal=False), "causal"), (dict(tie_word_embeddings=0), "Boolean"),
    (dict(rms_norm_eps=0), "rms_norm_eps"), (dict(rms_norm_eps=float("nan")), "rms_norm_eps"),
    (dict(rope_theta=0.9), "rope_theta"), (dict(rope_theta=float("inf")), "rope_theta"),
    (dict(rope_theta=10**400), "rope_theta"), (dict(rope_theta="50000"), "rope_theta"),
    (dict(rope_scaling={}), "unscaled"), (dict(partial_rotary_factor=0.5), "full"),
    (dict(rope_parameters={"rope_type": "default"}), "rope_parameters"),
    (dict(rope_parameters={"rope_type": "default", "rope_theta": 10000}), "conflicting"),
    (dict(rope_parameters={"rope_type": "linear", "rope_theta": 50000}), "rope_parameters"),
    (dict(rope_parameters={"rope_type": "default", "rope_theta": 50000, "factor": 2}), "rope_parameters"),
    (dict(pad_token_id=-1), "pad_token_id"), (dict(pad_token_id=37), "pad_token_id"),
    (dict(pad_token_id=True), "pad_token_id"),
  ]:
    rejected(lambda: api.from_llama(config | changes, weights), reason)
  rejected(lambda: api.from_llama(None, weights), "dictionary")
  rejected(lambda: api.from_llama(config, list(weights.values())), "state dictionary")


def invalid_tensors(api, config, weights):
  key = "model.layers.1.self_attn.k_proj.weight"
  bad = weights[key]
  base = {name: value for name, value in weights.items() if name != key}
  rejected(lambda: api.from_llama(config, base), "number")
  rejected(lambda: api.from_llama(config, dict(weights, extra=bad)), "number")
  rejected(lambda: api.from_llama(config, dict(base, unknown=bad)), key)
  for value in [None, bad.T, bad.unsqueeze(0), bad.clone().requires_grad_(), bad.half(),
      bad.to("meta"), bad.to_sparse(), bad.long(), bad * float("inf"), bad * float("nan")]:
    rejected(lambda: api.from_llama(config, base | {key: value}), key)
  embed = "model.embed_tokens.weight"
  for matrix in [None, weights[embed][:-1]]:
    rejected(lambda: api.from_llama(config, weights | {embed: matrix}), "embedding")
  for matrix in [weights[embed].double(), weights[embed].to("meta")]:
    rejected(lambda: api.from_llama(config, weights | {embed: matrix}), "FP32")
  shared = weights | {"lm_head.weight": weights[embed]}
  rejected(lambda: api.from_llama(config, shared), "shared storage")
  alias = weights | {"model.layers.1.self_attn.v_proj.weight": bad}
  rejected(lambda: api.from_llama(config, alias), "shared storage")
  # Non-contiguous views with the correct shape are still valid.
  view = bad.T.contiguous().T
  model = api.from_llama(config, base | {key: view})
  assert torch.equal(api.llama_state_dict(model)[key], bad)


def round_trip(api, device, tied):
  model = model_for(api, device, tied)
  config = config_for(tied)
  saved = deepcopy(model.state_dict())
  with torch.inference_mode():
    weights = api.llama_state_dict(model)
  assert len(weights) == 21
  left, right = "model.embed_tokens.weight", "lm_head.weight"
  assert (weights[left] is weights[right]) == tied
  assert all(not tensor.requires_grad and not tensor.is_inference() for tensor in weights.values())
  # Python stores first all real, then all imaginary rows within each head.
  for part, heads in [("q_proj", 3), ("k_proj", 1)]:
    matrix = saved[f"blocks.0.{part}.weight"].view(heads, 8, 24)
    rows = torch.cat((matrix[:, ::2], matrix[:, 1::2]), dim=1)
    assert torch.equal(weights[f"model.layers.0.self_attn.{part}.weight"], rows.flatten(0, 1))
  if tied:
    rejected(lambda: api.from_llama(config, weights | {right: weights[right].clone()}), "tied")
    offset = torch.empty((38, 24), device=device).zero_()
    rejected(lambda: api.from_llama(config, weights | {left: offset[:37], right: offset[1:]}), "tied")
    rejected(lambda: api.from_llama(config, weights | {right: weights[left]._neg_view()}), "tied")
    full = api.from_llama(config, weights)
    assert full.tokens.weight is full.head.weight
    del weights[right]
  else:
    invalid_options(api, config, weights)
    invalid_tensors(api, config, weights)
  rng = torch.get_rng_state()
  with torch.inference_mode():
    restored = api.from_llama(config, weights)
  assert torch.equal(rng, torch.get_rng_state())
  assert restored.config == model.config and restored.tokens.padding_idx == 7
  assert (restored.tokens.weight is restored.head.weight) == tied
  assert restored.training and all(p.requires_grad and not p.is_inference() for p in restored.parameters())
  weights[left].zero_()
  for net in [restored, model]:
    torch.testing.assert_close(net.state_dict(), saved, rtol=0, atol=0)
  ids = torch.tensor([[3, 7, 2, 12, 4]], device=device)
  scores = restored(ids)
  torch.testing.assert_close(scores, model(ids), rtol=0, atol=0)
  scores.sum().backward()
  assert all(p.grad is not None for p in restored.parameters())
  assert bool(restored.tokens.weight.grad[7].any()) == tied
  if tied:
    restored.tokens.weight = torch.nn.Parameter(restored.head.weight.detach())
    rejected(lambda: api.llama_state_dict(restored), "move_decoder")
  else:
    with torch.no_grad():
      restored.norm.weight[0] = float("nan")
    rejected(lambda: api.llama_state_dict(restored), "norm.weight")


def check_transfer(api, device):
  with TemporaryDirectory() as root, patch.dict(sys.modules, {"safetensors": None}):
    path = Path(root)
    (path / "config.json").write_text(json.dumps(config_for(False)))
    (path / "model.safetensors").touch()
    rejected(lambda: api.from_llama_dir(path), "install safetensors")
    with patch.dict(sys.modules, {"safetensors.torch": None}):
      net = model_for(api, device, False)
      rejected(lambda: api.save_llama_dir(net, path / "out"), "install safetensors")
      assert not (path / "out").exists()
  for tied in [False, True]:
    round_trip(api, device, tied)
  print(device, "Llama weights, options, isolated copies and invalid transfers passed")
