"""Run real tensor membership and guard the surrounding gradient history."""

from pathlib import Path
import sys

import numpy as np
import torch

sys.path.insert(0, str(Path.cwd()))
import membership as api

torch.set_num_threads(1)
x = torch.arange(16, dtype=torch.float64).requires_grad_(True)
tensor = (x * 3).reshape(4, 4).T
for source in (tensor, tensor.detach().numpy()):
  for key in (9, 9.5, 81, 3, -1, 0.0):
    assert api.member(key, source) is (key in source)
    assert api.absent(key, source) is (key not in source)
  assert api.missing({"ids": source, "mask": None}, ["ids", "mask", "targets"]) == ["targets"]
  assert api.check(dict(ids=source, mask=source > 0))
assert api.member(torch.tensor(9), tensor)
assert api.member(np.float32(9), tensor.detach().numpy())
assert api.member(tensor, [tensor])
try:
  api.member(tensor, [tensor.clone()])
except RuntimeError as error:
  assert "ambiguous" in str(error)
else:
  raise AssertionError("expected Python's tensor truth exception")
assert x.grad is None
tensor.sum().backward()
torch.testing.assert_close(x.grad, torch.full_like(x, 3))
