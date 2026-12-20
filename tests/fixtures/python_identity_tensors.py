"""Tied weights and gradients keep their identity through Python wrappers."""

from pathlib import Path
import sys
import torch

sys.path.insert(0, str(Path.cwd()))
import identity as api

torch.set_num_threads(1)
embedding = torch.nn.Embedding(19, 8)
head = torch.nn.Linear(8, 19, bias=False)
head.weight = embedding.weight
data = embedding.weight
distinct = data.detach()
assert api.same(data, head.weight)
assert api.fields(embedding, head) == (True, False)
assert api.lookup(head.state_dict(keep_vars=True), "weight", data)
assert not api.lookup(head.state_dict(), "weight", data)
assert api.repeated(dict(token=head.weight))
assert api.different(data, distinct) and distinct.data_ptr() == data.data_ptr()
assert api.different(data, data.clone())
assert api.same(data.dtype, torch.float32)
assert api.flags(data) == [False, True, False, False, True, True]
assert api.flags(data.grad)[0] is True
scores = head(embedding(torch.tensor([0, 3, 7])))
scores.sum().backward()
assert data.grad is not None
assert api.same(embedding.weight.grad, head.weight.grad)
assert api.flags(data.grad)[0] is False
assert torch.isfinite(data.grad).all()
