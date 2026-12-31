"""Exercise a real local Transformers client with no remote model or tokenizer."""

import argparse
from pathlib import Path
import sys

import torch
from torch.nn import functional
from transformers import LlamaConfig, LlamaForCausalLM


parser = argparse.ArgumentParser()
parser.add_argument("root")
parser.add_argument("--cuda", action="store_true")
parser.add_argument("--kernels", action="store_true", help="check the companion Goo TileLang package")
args = parser.parse_args()
if args.root != "installed":
  sys.path.insert(0, str(Path(args.root).resolve()))
import rotary_lm as api

if args.root == "installed":
  assert Path(api.__file__).is_relative_to(sys.prefix)
device = "cuda" if args.cuda else "cpu"
torch.set_num_threads(1)
torch.use_deterministic_algorithms(True)


def guide():
  path = Path(__file__).resolve().parents[1] / "rfcs/0239-llama-weight-transfer.md"
  example = path.read_text(encoding="utf-8").split("```python\n")[1].split("```")[0]
  exec(compile(example, str(path), "exec"), {})


def source_model(kv_heads, tied):
  torch.manual_seed(891)
  config = LlamaConfig(vocab_size=83, hidden_size=48, num_hidden_layers=2,
    num_attention_heads=4, num_key_value_heads=kv_heads, intermediate_size=83,
    max_position_embeddings=64, pad_token_id=0, tie_word_embeddings=tied,
    rms_norm_eps=2e-6, rope_parameters=dict(rope_type="default", rope_theta=500000.0))
  config._attn_implementation = "eager"
  source = LlamaForCausalLM(config).to(device)
  if tied:
    source.tie_weights()
  assert (source.lm_head.weight is source.model.embed_tokens.weight) == tied
  return source


def scores(source, ids, keep):
  positions = None if keep is None else (keep.long().cumsum(-1) - 1).clamp_min(0)
  return source(input_ids=ids, attention_mask=keep, position_ids=positions, use_cache=False).logits


def close(a, b, atol=1e-5, rtol=1e-4):
  torch.testing.assert_close(a, b, atol=atol, rtol=rtol)
  return float((a.detach() - b.detach()).abs().max())


def objective(logits, ids, keep):
  valid = keep[:, 1:] & keep[:, :-1]
  return functional.cross_entropy(logits[:, :-1][valid], ids[:, 1:][valid])


def gradients(source, target, *, atol=1e-5):
  # Align the reference gradients directly from their module objects.
  # Interleave split query and key channels independently of the importer.
  mapping = [(source.model.embed_tokens, target.tokens), (source.model.norm, target.norm)]
  if not source.config.tie_word_embeddings:
    mapping.append((source.lm_head, target.head))
  worst = 0.0
  for layer, block in zip(source.model.layers, target.blocks, strict=True):
    for name, heads in [("q_proj", source.config.num_attention_heads),
        ("k_proj", source.config.num_key_value_heads)]:
      grad = getattr(layer.self_attn, name).weight.grad
      rows = grad.reshape(heads, -1, grad.size(1))
      first, second = rows.chunk(2, dim=1)
      expected = torch.stack((first, second), dim=2).reshape_as(grad)
      worst = max(worst, close(getattr(block, name).weight.grad, expected, atol))
    mapping.extend([(layer.input_layernorm, block.attention_norm),
      (layer.self_attn.v_proj, block.v_proj), (layer.self_attn.o_proj, block.out_proj),
      (layer.post_attention_layernorm, block.ffn_norm), (layer.mlp.gate_proj, block.gate_proj),
      (layer.mlp.up_proj, block.up_proj), (layer.mlp.down_proj, block.down_proj)])
  assert len(mapping) + 2 * len(target.blocks) == len(list(target.parameters()))
  for left, right in mapping:
    worst = max(worst, close(left.weight.grad, right.weight.grad, atol))
  return worst


@torch.no_grad()
def generation(source, model, ids, keep):
  expected, live = ids, keep
  for _ in range(6):
    token = scores(source, expected, live)[:, -1].argmax(-1, keepdim=True)
    expected = torch.cat((expected, token), dim=1)
    live = torch.cat((live, torch.ones_like(live[:, :1])), dim=1)
  for cache in [False, True]:
    actual = api.generate(model, ids, keep, max_new_tokens=6, use_cache=cache)
    assert torch.equal(expected, actual), (expected, actual)


def addresses(tensors):
  return {t.untyped_storage().data_ptr() for t in tensors}


def check_storage(source, model):
  # Both transformations isolate the result, including a shared vocabulary.
  state = source.state_dict()
  exported = api.llama_state_dict(model)
  assert state.keys() == exported.keys()
  original = addresses(state.values())
  local = addresses(model.parameters())
  result = addresses(exported.values())
  assert not (original & local or original & result or local & result)
  assert len(original) == len(local) == len(result) == len(state) - int(source.config.tie_word_embeddings)
  for name, tensor in exported.items():
    close(tensor, state[name], 0, 0)
  source.load_state_dict(exported, strict=True)


def compare(kv, tied, compact):
  source = source_model(kv, tied)
  ids = torch.randint(1, source.config.vocab_size, (3, 19), device=device)
  keep = torch.ones_like(ids, dtype=torch.bool)
  keep[1, :5] = False
  keep[2, 1::3] = False
  ids[~keep] = 0
  ids[0, 2] = 0  # Really look up pad_token_id and check its gradient.
  source_opt = torch.optim.AdamW(source.parameters(), lr=0.001, eps=1e-5, foreach=False)
  objective(scores(source, ids, keep), ids, keep).backward()
  source_opt.step()
  source_opt.zero_grad(set_to_none=True)
  config = source.config.to_dict()
  cpu_state = torch.get_rng_state()
  if args.cuda:
    gpu_state = torch.cuda.get_rng_state()
  with torch.inference_mode():
    model = api.from_llama(config, source.state_dict(), compact_attention=compact,
      checkpoint_blocks=tied)
    check_storage(source, model)
  assert torch.equal(cpu_state, torch.get_rng_state())
  if args.cuda:
    assert torch.equal(gpu_state, torch.cuda.get_rng_state())
  assert model.training and (model.tokens.weight is model.head.weight) == tied
  assert model.config["padding_idx"] == 0
  assert model.config["rms_norm_eps"] == config["rms_norm_eps"]
  assert model.config["rope_theta"] == 500000.0
  rebuilt = api.move_decoder(api.make_decoder(**model.config), device)
  rebuilt.load_state_dict(model.state_dict(), strict=True)
  with torch.no_grad():
    worst = close(model(ids), scores(source, ids, None))
    logits = model(input_ids=ids, attention_mask=keep)
    assert not logits[~keep].any()
    close(rebuilt(ids, keep), logits)
    worst = max(worst, close(logits[keep], scores(source, ids, keep)[keep]))
  optimizers = [torch.optim.AdamW(net.parameters(), lr=0.001, eps=1e-5, foreach=False)
    for net in (model, source)]
  grad_error, update_error = 0.0, 0.0
  for _ in range(2):
    for opt in optimizers:
      opt.zero_grad(set_to_none=True)
    a = objective(scores(source, ids, keep), ids, keep)
    b = objective(model(ids, keep), ids, keep)
    close(a, b)
    a.backward()
    b.backward()
    grad_error = max(grad_error, gradients(source, model))
    if not tied:
      assert not model.tokens.weight.grad[0].any()
    for opt in optimizers:
      opt.step()
    current = source.state_dict()
    for name, tensor in api.llama_state_dict(model).items():
      update_error = max(update_error, close(tensor, current[name]))
  generation(source.eval(), model.eval(), ids, keep)
  print(f"kv={kv} tied={tied} max errors logits={worst:.3g} gradients={grad_error:.3g} "
    f"weights={update_error:.3g} cached and uncached tokens match")


@torch.no_grad()
def reduced(dtype):
  source = source_model(2, False).to(dtype=dtype).eval()
  model = api.from_llama(source.config.to_dict(), source.state_dict()).eval()
  check_storage(source, model)
  ids = torch.randint(1, source.config.vocab_size, (2, 16), device=device)
  expected = scores(source, ids, None)
  actual = model(ids)
  assert actual.dtype == dtype
  tolerance = 0.008 if dtype == torch.bfloat16 else 0.001
  error = close(actual, expected, tolerance, tolerance)
  print(f"{dtype} round trip exact, max logit error={error:.3g}")


class Factors(torch.nn.Module):
  # Transformers stores all real coordinates in a rotary head before
  # the imaginary ones. Move the output coordinates of B accordingly.
  def __init__(self, layer, heads):
    super().__init__()
    a, b = layer.lora_a.detach(), layer.lora_b.detach()
    self.a = torch.nn.Parameter(a.clone())
    self.b = torch.nn.Parameter(self.unpack(b, heads).clone())
    self.heads = heads

  @staticmethod
  def unpack(value, heads):
    if not heads:
      return value
    pairs = value.reshape(heads, -1, 2, value.shape[1])
    return pairs.transpose(1, 2).reshape_as(value)

  def forward(self, base):
    return base + (self.b @ self.a) * 1.5


def adapters():
  source = source_model(2, True).requires_grad_(False)
  model = api.from_llama(source.config.to_dict(), source.state_dict(),
    compact_attention=True, checkpoint_blocks=True)
  api.add_lora(model, 4, alpha=6.0, targets=["q_proj", "v_proj", "k_proj"])
  pairs = []
  for layer, block in zip(source.model.layers, model.blocks, strict=True):
    for name, heads in [("q_proj", 4), ("k_proj", 2), ("v_proj", 0)]:
      remote, local = getattr(layer.self_attn, name), getattr(block, name)
      adapter = Factors(local, heads)
      torch.nn.utils.parametrize.register_parametrization(remote, "weight", adapter)
      pairs.append((remote, local, adapter))
  optimizers = [torch.optim.AdamW([p for p in net.parameters() if p.requires_grad],
    lr=0.002, eps=1e-5, foreach=False) for net in (model, source)]
  max_grad, max_error = 0.0, 0.0
  for _ in range(3):
    ids = torch.randint(1, 83, (3, 11), device=device)
    keep = torch.ones_like(ids, dtype=torch.bool)
    keep[0, :4] = False
    keep[1, 1:3] = False
    for opt in optimizers:
      opt.zero_grad(set_to_none=True)
    expected, actual = scores(source, ids, keep), model(ids, keep)
    max_error = max(max_error, close(actual[keep], expected[keep]))
    for logits in (expected, actual):
      objective(logits, ids, keep).backward()
    for remote, local, adapter in pairs:
      grad = adapter.unpack(local.lora_b.grad, adapter.heads)
      max_grad = max(max_grad, close(adapter.a.grad, local.lora_a.grad), close(adapter.b.grad, grad))
    for opt in optimizers:
      opt.step()
  for remote, _, _ in pairs:
    torch.nn.utils.parametrize.remove_parametrizations(remote, "weight", leave_parametrized=True)
  exported = api.llama_state_dict(api.merge_lora(model))
  worst = max(close(tensor, exported[key]) for key, tensor in source.state_dict().items())
  fresh = source_model(2, True)
  fresh.load_state_dict(exported, strict=True)
  generation(source.eval(), model.eval(), ids, keep)
  generation(fresh.eval(), model, ids, keep)
  print(f"LoRA 3 steps and strict export, max errors logits={max_error:.3g} "
    f"gradients={max_grad:.3g} weights={worst:.3g}")


def kernel_training():
  import transformer_kernels as kernels

  # Match the head width used by the narrow CUDA attention schedules.
  torch.manual_seed(135)
  config = LlamaConfig(vocab_size=257, hidden_size=128, num_hidden_layers=2,
    num_attention_heads=4, num_key_value_heads=2, intermediate_size=256,
    max_position_embeddings=128, rms_norm_eps=1e-5)
  config._attn_implementation = "eager"
  source = LlamaForCausalLM(config).to(device)
  model = api.from_llama(config.to_dict(), source.state_dict(), checkpoint_blocks=True)
  ids = torch.randint(0, config.vocab_size, (2, 64)).to(device)
  keep = torch.ones_like(ids, dtype=torch.bool)
  optimizers = [torch.optim.AdamW(net.parameters(), lr=0.001, eps=1e-4, foreach=False)
    for net in (source, model)]
  api.set_kernels(model, attention=kernels.FlashAttention.apply, swiglu=kernels.SwiGLU.apply)
  check_storage(source, model)

  # FP32 CUDA tile products use TF32 inputs.
  expected = scores(source, ids, None)
  actual = model(ids)
  logits = close(actual, expected, 0.002 if args.cuda else 1e-5)
  a = objective(expected, ids, keep)
  b = objective(actual, ids, keep)
  loss = close(a, b, 0.0002 if args.cuda else 1e-5)
  a.backward()
  b.backward()
  error = gradients(source, model, atol=2e-4 if args.cuda else 1e-5)
  for optimizer in optimizers:
    optimizer.step()
  current = source.state_dict()
  exported = api.llama_state_dict(model)
  assert current.keys() == exported.keys()
  update = max(close(exported[k], v, 0.0003 if args.cuda else 1e-5) for k, v in current.items())

  # Warm the prefix once. Decode with compact keys and values and check
  # every greedy token against a full reference pass after the update.
  with torch.no_grad():
    source.eval()
    model.eval()
    tokens = ids
    for _ in range(3):
      token = scores(source, tokens, None)[:, -1].argmax(-1, keepdim=True)
      tokens = torch.cat((tokens, token), dim=1)
    decoded = api.generate(model, ids, max_new_tokens=3, use_cache=True)
    assert torch.equal(decoded, tokens), (decoded[:, -3:], tokens[:, -3:])
  print(f"TileLang GQA max errors logits={logits:.3g} loss={loss:.3g} "
    f"gradients={error:.3g} AdamW weights={update:.3g}, cached tokens match")


if args.kernels:
  kernel_training()
else:
  guide()
  adapters()
  for options in [(4, False, False), (2, True, True), (1, False, True)]:
    compare(*options)
  for precision in [torch.bfloat16, torch.float16]:
    reduced(precision)
print("Llama transfer passed", device, api.__file__)
