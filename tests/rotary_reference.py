"""A row-at-a-time oracle for the Goo rotary decoder."""

import math

import torch
from torch import nn
from torch.nn import functional


class Scale(nn.Module):
  def __init__(self, width, epsilon=1e-5):
    super().__init__()
    self.epsilon = epsilon
    self.weight = nn.Parameter(torch.ones(width))

  def forward(self, x):
    variance = x.square().mean(dim=-1, keepdim=True)
    return self.weight * x / (variance + self.epsilon).sqrt()


def rotate(x, theta=10000.0):
  # Treat adjacent coordinates as one complex value. Only the reference
  # packs rows, so no padding or mask participates in computing positions.
  _, length, width = x.shape
  dtype = torch.float64 if x.dtype == torch.float64 else torch.float32
  frequency = [1 / theta ** (i / width) for i in range(0, width, 2)]
  angles = torch.outer(torch.arange(length, dtype=dtype, device=x.device),
    torch.tensor(frequency, dtype=dtype, device=x.device))
  rotation = torch.polar(torch.ones_like(angles), angles)
  pairs = torch.view_as_complex(x.to(dtype).contiguous().view(x.shape[:-1] + (-1, 2)))
  return torch.view_as_real(pairs * rotation).flatten(-2).to(x.dtype)


class Block(nn.Module):
  def __init__(self, width, heads, ff_width, kv_heads, epsilon=1e-5, theta=10000.0):
    super().__init__()
    self.theta = theta
    self.heads = heads
    self.kv_heads = kv_heads or heads
    kv_width = width // heads * self.kv_heads
    self.attention_norm = Scale(width, epsilon)
    self.q_proj = nn.Linear(width, width, bias=False)
    self.k_proj = nn.Linear(width, kv_width, bias=False)
    self.v_proj = nn.Linear(width, kv_width, bias=False)
    self.out_proj = nn.Linear(width, width, bias=False)
    self.ffn_norm = Scale(width, epsilon)
    self.gate_proj = nn.Linear(width, ff_width, bias=False)
    self.up_proj = nn.Linear(width, ff_width, bias=False)
    self.down_proj = nn.Linear(ff_width, width, bias=False)

  def forward(self, x):
    length, width = x.shape
    norm = self.attention_norm(x)

    def split(project, heads):
      return project(norm).reshape(length, heads, -1).permute(1, 0, 2)

    # Expand for an ordinary dense attention calculation. The Goo
    # implementation must pass only the stored heads to PyTorch.
    groups = self.heads // self.kv_heads
    q = rotate(split(self.q_proj, self.heads), self.theta)
    k = rotate(split(self.k_proj, self.kv_heads), self.theta).repeat_interleave(groups, dim=0)
    v = split(self.v_proj, self.kv_heads).repeat_interleave(groups, dim=0)
    weights = q @ k.transpose(-1, -2) / math.sqrt(width // self.heads)
    future = torch.ones(length, length, dtype=torch.bool, device=x.device).triu(1)
    probabilities = weights.masked_fill(future, -torch.inf).softmax(-1)
    mixed = (probabilities @ v).permute(1, 0, 2).reshape(length, width)
    hidden = x + self.out_proj(mixed)
    norm = self.ffn_norm(hidden)
    update = functional.silu(self.gate_proj(norm)) * self.up_proj(norm)
    return hidden + self.down_proj(update)


class Reference(nn.Module):
  def __init__(self, *, vocab_size, width, heads, layers, ff_width, max_length,
      compact_attention=False, kv_heads=0, tie_embeddings=False,
      rms_norm_eps=1e-5, rope_theta=10000.0, padding_idx=-1):
    super().__init__()
    self.tokens = nn.Embedding(vocab_size, width, padding_idx=None if padding_idx < 0 else padding_idx)
    self.blocks = nn.Sequential(*(Block(width, heads, ff_width, kv_heads, rms_norm_eps, rope_theta)
      for _ in range(layers)))
    self.norm = Scale(width, rms_norm_eps)
    self.head = nn.Linear(width, vocab_size, bias=False)
    if tie_embeddings:
      self.tokens.weight = self.head.weight

  def forward(self, input_ids, attention_mask):
    if attention_mask is None:
      attention_mask = torch.ones_like(input_ids, dtype=torch.bool)
    rows = []
    for ids, mask in zip(input_ids, attention_mask, strict=True):
      indices = mask.nonzero().flatten()
      if not len(indices):
        rows.append(self.head.weight.new_zeros(len(ids), self.head.out_features))
        continue
      tokens = self.tokens(ids[indices])
      logits = self.head(self.norm(self.blocks(tokens)))
      zeros = logits.new_zeros(len(ids), self.head.out_features)
      rows.append(zeros.index_copy(0, indices, logits))
    return torch.stack(rows)
