"""Check tensor comparisons, indexing, explicit truth and gradient flow."""

import operator
from pathlib import Path
import sys

import numpy as np
import torch

sys.path.insert(0, str(Path.cwd()))
import comparisons as api

torch.set_num_threads(1)
array = np.arange(-6, 12).reshape(3, 6).T
for data in (array, torch.tensor(array)):
  assert not api.small(data)
  assert api.small(data[:2, :1])
  for name in ["eq", "ne", "lt", "le", "gt", "ge"]:
    compare = getattr(operator, name)
    goo = getattr(api, name)
    for x, y in [(data, 2), (2, data), (data, data), (data, data[:, 0:1])]:
      actual = goo(x, y)
      assert type(actual) is type(data)
      np.testing.assert_array_equal(actual, compare(x, y))
  np.testing.assert_array_equal(api.mask(data), (data >= 0) & (data < 8))

labels = torch.tensor([[3, -100, 1, 2], [-100, 2, -100, 4]])
for width in (1, 7, 101):
  scores = torch.randn(4, 2, width, dtype=torch.float64).transpose(0, 1)
  x, y = scores.detach().requires_grad_(), scores.detach().requires_grad_()
  actual = api.item(x, labels)
  expected = y[labels != -100]
  assert torch.equal(actual, expected)
  actual.square().mean().backward()
  expected.square().mean().backward()
  assert torch.equal(x.grad, y.grad)
  assert not x.grad[labels == -100].any()
