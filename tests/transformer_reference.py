"""Independent PyTorch CPU transformer and checkpoint comparison helpers."""

import torch
from torch import nn
import torch.nn.functional as functional


def exact(a, b):
  assert type(a) is type(b)
  if torch.is_tensor(a):
    torch.testing.assert_close(a, b, atol=0, rtol=0)
  elif isinstance(a, dict):
    assert a.keys() == b.keys()
    for key in a:
      exact(a[key], b[key])
  elif isinstance(a, (list, tuple)):
    for x, y in zip(a, b, strict=True):
      exact(x, y)
  else:
    assert a == b, (a, b)


def reference(vocab_size, width, heads, layers, ff_width, kernel, context=16, tie_embeddings=False):
  def layer():
    return nn.TransformerEncoderLayer(
      width, heads, ff_width, dropout=0.0, batch_first=True,
      activation=(lambda x: x.relu().square()) if kernel else functional.gelu,
    )

  model = nn.ModuleDict({
    "tokens": nn.Embedding(vocab_size, width, device="meta" if tie_embeddings else None),
    "positions": nn.Embedding(context, width),
  })
  if layers == 1:
    model["layer"] = layer()
  else:
    model["layers"] = nn.ModuleList(layer() for _ in range(layers))
  model["norm"] = nn.RMSNorm(width, eps=1e-5) if kernel else nn.LayerNorm(width)
  model["head"] = nn.Linear(width, vocab_size)
  if tie_embeddings:
    model["tokens"].weight = model["head"].weight
  return model


def predict(model, x, ordered_rms):
  length = x.size(1)
  output = model["tokens"](x) + model["positions"](torch.arange(length))
  mask = nn.Transformer.generate_square_subsequent_mask(length)
  for block in (model["layers"] if "layers" in model else [model["layer"]]):
    output = block(output, src_mask=mask)
  norm = model["norm"]
  if ordered_rms:
    from sums import ordered
    # AdamW amplifies tiny differences near zero. Use the same fixed
    # reduction order as the kernel for this optimizer comparison.
    squares = ordered(output.square()).unsqueeze(-1)
    output = output * (squares / output.size(-1) + norm.eps).rsqrt() * norm.weight
  else:
    output = norm(output)
  return model["head"](output)


def causal_scores(model, ids, kernel):
  batch, length = ids.shape
  state = model["tokens"](ids) + model["positions"](torch.arange(length, device=ids.device))
  for layer in model["layers"] if "layers" in model else [model["layer"]]:
    module = layer.self_attn
    qkv = functional.linear(state, module.in_proj_weight, module.in_proj_bias)
    q, k, v = (t.reshape(batch, length, module.num_heads, -1).transpose(1, 2)
      for t in qkv.chunk(3, dim=-1))
    y = functional.scaled_dot_product_attention(q, k, v, is_causal=True)
    output = module.out_proj(y.transpose(1, 2).reshape(batch, length, -1))
    x = layer.norm1(state + output)
    state = layer.norm2(x + layer.linear2(layer.activation(layer.linear1(x))))
  if kernel:
    from sums import ordered
    squares = ordered(state.square()).unsqueeze(-1)
    state = state * (squares / state.size(-1) + model["norm"].eps).rsqrt() * model["norm"].weight
  else:
    state = model["norm"](state)
  return model["head"](state)
