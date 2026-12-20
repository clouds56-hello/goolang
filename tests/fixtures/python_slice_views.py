"""Compare direct array and tensor views with the corresponding Python code."""

from pathlib import Path
import sys
from types import ModuleType

import numpy as np
import torch

sys.path.insert(0, str(Path.cwd()))
sys.modules["goo_grid"] = ModuleType("goo_grid")
import access as api

torch.set_num_threads(1)
array = np.arange(35, dtype="float64").reshape(5, 7).T
a, b = api.pair(array)
assert np.shares_memory(a, b) and np.shares_memory(array, b)
assert a.strides == b.strides == array.strides
np.testing.assert_array_equal(a, array[:, :-1])
np.testing.assert_array_equal(b, array[:, 1:])
api.assign(a, -1, 100)
assert np.all(array[:, -2] == 100)
assert api.to_list(array) == array[:, 0].tolist()

for width in [1, 2, 8]:
  values = torch.arange(3 * width * 7, dtype=torch.float64).view(width, 3, 7).transpose(0, 1)
  x = values.detach().requires_grad_()
  y = values.detach().requires_grad_()
  left, right = api.pair(x)
  assert left.stride() == right.stride() == x.stride()
  assert left.storage_offset() == 0
  assert right.storage_offset() == x.stride(1)
  assert left.untyped_storage().data_ptr() == right.untyped_storage().data_ptr() == x.untyped_storage().data_ptr()
  actual = api.project(x)
  expected = (y[:, :-1] * 2 - y[:, 1:]).square().sum()
  actual.backward()
  expected.backward()
  assert torch.equal(actual, expected) and torch.equal(x.grad, y.grad)
  for key in [0, -1, torch.tensor([1, 0]), torch.tensor([True, False, True]), None, Ellipsis]:
    assert torch.equal(api.offset(x, key), x[key, -2:, :])
  with torch.no_grad():
    api.assign(x, -1, torch.ones(7))
  assert torch.equal(values[:, -1], torch.ones(3, 7))

try:
  api.assign(x, -1, 2)
except RuntimeError as error:
  assert "grad" in str(error)
else:
  raise AssertionError("lost autograd protection for a leaf")
