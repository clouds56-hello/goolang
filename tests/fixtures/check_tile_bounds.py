"""Check clipping, original tile coordinates and explicit attention tuning."""
import math
import os
from pathlib import Path
import sys
from unittest.mock import patch

import torch

sys.path.insert(0, str(Path.cwd()))
import bounded as ops

device = os.environ.get("GOO_DEVICE", "cpu")
torch.manual_seed(273)


def check_storage_order():
  # A three-cycle exposes a swapped permutation and its inverse.
  x = torch.randn(2, 3, 5, 32, device=device, dtype=torch.bfloat16)
  out = ops.pack(x)
  torch.testing.assert_close(out, x, rtol=0, atol=0)
  assert out.data_ptr() != x.data_ptr()
  assert out.permute(1, 2, 0, 3).is_contiguous()


def check_windows():
  # Both edges clip. Some loops are shorter than the pipeline depth.
  for rows in (9, 1, 2):
    x = torch.arange(2 * rows * 64, dtype=torch.float32, device=device).reshape(2, rows, 64)
    expected = x.clone()
    expected[:, 1:] += x[:, :-1]
    expected[:, :-1] += x[:, 1:]
    torch.testing.assert_close(ops.neighbor_sum(x, False), expected)
    torch.testing.assert_close(ops.neighbor_sum(x, True), torch.zeros_like(x))
    if rows == 9:
      # The left half has work and the right half is empty in a single launch.
      middle = torch.stack([x[:, i:rows - i - 1].sum(1) for i in range(rows)], 1)
      torch.testing.assert_close(ops.suffix_sum(x, True), middle)
      torch.testing.assert_close(ops.suffix_sum(x, False), x.flip(1).cumsum(1).flip(1))


def check_attention():
  # The first 32 queries see no keys. Both the 32- and 64-row
  # schedules must handle the tail and agree on the causal diagonal.
  m, n, dim = 99, 67, 32
  dtype = torch.float16 if device == "cuda" else torch.float32
  q, k, v = [torch.randn(1, 2, s, dim, device=device, dtype=dtype) for s in (m, n, n)]
  grad = torch.randn_like(q)
  scale = 1.0 / math.sqrt(dim)
  inputs = q, k, v
  ref_q, ref_k, ref_v = [x.float().detach().requires_grad_() for x in inputs]
  scores = (ref_q @ ref_k.transpose(-2, -1)) * scale
  mask = torch.ones(m, n, device=device, dtype=torch.bool).triu(n - m + 1)
  scores = scores.masked_fill(mask, -math.inf)
  logs = scores.logsumexp(-1)
  empty = logs.isneginf().unsqueeze(-1)
  probs = scores.masked_fill(empty, 0.0).softmax(-1).masked_fill(empty, 0.0)
  expected = probs @ ref_v
  grads = torch.autograd.grad(expected, (ref_q, ref_k, ref_v), grad.float())

  # Prefer the non-square choice at each site. CPU takes the first
  # eligible tuple. The second call should reuse all three choices.
  timings = ([2] * 5 + [1] * 5) * 3
  with patch.object(torch.cuda.Event, "elapsed_time", side_effect=timings) as timer:
    for repeat in range(2):
      if repeat:
        timer.side_effect = AssertionError("repeated attention profiling")
      out, lse = ops.measure_fwd(*inputs, scale, True)
      dq, dk, dv = ops.measure_bwd(*inputs, out, lse, grad, scale, True)
      assert timer.call_count == (30 if device == "cuda" else 0)
      for got, ref in zip((out, lse, dq, dk, dv), (expected, logs, *grads), strict=True):
        torch.testing.assert_close(got.float(), ref, atol=0.004, rtol=0.02)
      assert out[:, :, :32].count_nonzero() == dq[:, :, :32].count_nonzero() == 0
      assert lse[:, :, :32].isneginf().all()


check_storage_order()
check_windows()
check_attention()
