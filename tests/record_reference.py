"""Independent byte and two-merge encodings for prompt and completion tests."""

import torch

vocab = b"GBPE\x01a\0b\0\0\x01\0\x01"


def encode(text, bpe):
  data = text.encode()
  if not bpe:
    return list(data)
  # The two rules learn ab and abab. Match a field at a time.
  ids = []
  while data:
    if data.startswith(b"abab"):
      ids.append(257)
      data = data[4:]
    elif data.startswith(b"ab"):
      ids.append(256)
      data = data[2:]
    else:
      ids.append(data[0])
      data = data[1:]
  return ids


def batch(rows, bpe):
  parts = [(encode(p, bpe), encode(c, bpe)) for p, c in rows]
  width = max(len(p) + len(c) - 1 for p, c in parts)
  x = torch.zeros(len(rows), width, dtype=torch.long)
  y = torch.full_like(x, -100)
  for i, (p, c) in enumerate(parts):
    x[i, :len(p) + len(c) - 1] = torch.tensor(p + c[:-1])
    y[i, len(p) - 1:len(p) + len(c) - 1] = torch.tensor(c)
  return x, y
