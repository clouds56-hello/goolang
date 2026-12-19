"""Independent shard sampler and observations at the PyTorch boundary."""

from contextlib import redirect_stdout
from io import StringIO
import os
from unittest.mock import patch

import torch
from torch import nn
import torch.nn.functional as functional


def shard_batches(inputs, shuffle, *, context=16, batch_size=16, depth=3):
  # Independent key stream. Neither group offsets nor keys reset on a
  # file change. The token windows themselves never span files.
  mask = (1 << 64) - 1

  def key(i):
    x = (42 + (i + 1) * 0x9e3779b97f4a7c15) & mask
    x = ((x ^ (x >> 30)) * 0xbf58476d1ce4e5b9) & mask
    x = ((x ^ (x >> 27)) * 0x94d049bb133111eb) & mask
    return x ^ (x >> 31)

  start = 0
  while True:
    for shard, values in enumerate(inputs):
      rows = torch.tensor([values[i:i + context + 1] for i in range(len(values) - context)])
      for group in rows.split(batch_size * depth):
        if shuffle:
          order = sorted(range(len(group)), key=lambda i: key(start + i))
          group = group[order]
        for batch in group.split(batch_size):
          yield shard, batch
        start += len(group)


def observe(main, env, vocab_size, output=None):
  xs, ys = [], []
  embed = nn.Embedding.forward
  loss = functional.cross_entropy

  def capture_x(layer, x):
    if x.ndim == 2 and layer.num_embeddings == vocab_size and torch.is_grad_enabled():
      xs.append(x.clone())
    return embed(layer, x)

  def capture_y(scores, labels, **kwargs):
    if torch.is_grad_enabled():
      ys.append(labels.reshape_as(xs[-1]).clone())
    return loss(scores, labels, **kwargs)

  with patch.dict(os.environ, env), redirect_stdout(output or StringIO()):
    with patch.object(nn.Embedding, "forward", capture_x), patch.object(functional, "cross_entropy", capture_y):
      main()
  return list(zip(xs, ys, strict=True))


def verify(seen, expected):
  assert len(seen) == len(expected)
  for (x, y), (_, rows) in zip(seen, expected):
    assert torch.equal(x, rows[:, :-1]) and torch.equal(y, rows[:, 1:])
