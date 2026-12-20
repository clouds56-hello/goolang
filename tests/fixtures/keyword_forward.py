"""Install both Goo components and call a captured forward method from PyTorch."""

import gc
import inspect
from pathlib import Path
import sys
import weakref

import torch
from torch import nn
from torch.nn import functional

import causal_epoch
import keyword_model

for module in (causal_epoch, keyword_model):
  assert Path(module.__file__).is_relative_to(sys.prefix)

torch.set_num_threads(1)
torch.manual_seed(531)


class Reference(nn.Module):
  def __init__(self):
    super().__init__()
    self.tokens = nn.Embedding(17, 8)
    self.output = nn.Linear(8, 17)

  def forward(self, input_ids, attention_mask):
    return self.output(self.tokens(input_ids) * attention_mask.unsqueeze(-1))


model = keyword_model.make_model(17, width=8).double()
reference = Reference().double()
reference.load_state_dict(model.state_dict())
assert str(inspect.signature(model.forward)) == "(input_ids, attention_mask)"
assert set(model.state_dict()) == {"tokens.weight", "output.weight", "output.bias"}
optimizer = torch.optim.AdamW(model.parameters(), lr=0.01)
other = torch.optim.AdamW(reference.parameters(), lr=0.01)


def exact(x, y):
  torch.testing.assert_close(x, y, atol=0, rtol=0)


def observe(report):
  assert report["tokens"] == 5 and report["updates"] == 1
  for name, parameter in model.named_parameters():
    assert parameter.grad is not None
    exact(parameter.grad, reference.get_parameter(name).grad)
  exact(model.state_dict(), reference.state_dict())
  exact(optimizer.state_dict(), other.state_dict())
  reports.append(report)


reports = []
mask = torch.tensor([[0, 1, 1, 1, 1], [1, 1, 1, 0, 0]], dtype=torch.bool)
for _ in range(3):
  ids = torch.randint(17, mask.shape)
  batch = dict(attention_mask=mask, input_ids=ids)
  other.zero_grad(set_to_none=True)
  logits = reference(**batch)
  exact(model(**batch), logits)
  labels = ids[:, 1:].masked_fill(~(mask[:, :-1] & mask[:, 1:]), -100)
  loss = functional.cross_entropy(logits[:, :-1].flatten(0, 1), labels.flatten(), reduction="sum")
  loss.backward()
  for parameter in reference.parameters():
    parameter.grad.div_(5)
  other.step()
  report = causal_epoch.train_epoch(model, optimizer, [batch], on_update=observe)
  assert report == reports[-1] and report["loss"] == loss.item() / 5
  assert all(parameter.grad is None for parameter in model.parameters())
assert len(reports) == 3

try:
  model(input_ids=ids)
except TypeError:
  pass
else:
  raise AssertionError("missing attention_mask")
forward = model.forward
parent = weakref.ref(model)
del model
gc.collect()
assert parent() is None
exact(forward(**batch), reference(**batch))
print(keyword_model.__file__, "keyword forward, gradients and 3 AdamW steps matched")
