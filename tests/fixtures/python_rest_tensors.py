"""Keep the original tensor objects when unpacking a loader or a shape."""

from pathlib import Path
import sys

import torch

sys.path.insert(0, str(Path.cwd()))
import rest as api


torch.set_num_threads(1)
weight = torch.nn.Parameter(torch.arange(8.0))
x = torch.randn(2, 3, 5, 8, requires_grad=True)
target = torch.ones_like(x)
mask = torch.rand_like(x) > 0.5
assert api.batch(x.shape) == ([2, 3], 5, 8)
assert api.batch(target.flatten(0, 2).shape) == ([], 30, 8)
rows = [(x, target), (x, mask, target), (x, mask, weight, target)]
loader = torch.utils.data.DataLoader(rows, batch_size=None, collate_fn=lambda row: row)
calls = []


def step(row, inputs, extras, labels):
  assert row is rows[len(calls)] and inputs is x and labels is target
  assert type(extras) is list
  assert all(a is b for a, b in zip(extras, row[1:-1], strict=True))
  loss = (inputs - labels).square()
  if extras:
    loss = loss * extras[0]
  if len(extras) > 1:
    loss = loss * extras[1]
  calls.append(loss.sum())


api.apply(loader, step)
assert len(calls) == 3
total = sum(calls)
expected = ((x - target).square() * (1.0 + mask + mask * weight)).sum()
torch.testing.assert_close(total, expected)
torch.testing.assert_close(torch.autograd.grad(total, (x, weight)),
  torch.autograd.grad(expected, (x, weight)))
