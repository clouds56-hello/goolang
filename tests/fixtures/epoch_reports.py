"""Run a Goo consumer of the epoch package with a Python model and hook."""

import math
import sys

import torch

sys.path.insert(0, ".")
import client


class Lookup(torch.nn.Embedding):
  def forward(self, input_ids):
    return super().forward(input_ids)


model = Lookup(2, 2)
torch.nn.init.zeros_(model.weight)
optimizer = torch.optim.SGD(model.parameters(), lr=0.1)
batches = [dict(input_ids=torch.tensor([[0, 1, 0], [1, 0, 1]]))]
observed = []


def update(report):
  assert model.weight.grad is not None
  assert type(report) is dict and client.retain(report) is report
  assert client.counts(report) == (1, 2, 4, 2, 1)
  observed.append(report)
  report["tokens"] = 9


training, validation = client.cycle(model, optimizer, batches, update)
assert len(observed) == 1 and client.counts(observed[0])[2] == 9
assert model.weight.grad is None and model.training
assert type(training) is type(validation) is dict
assert len(training) == len(validation) == 7
assert client.retain(training) is training and client.retain(validation) is validation
assert client.counts(training) == (1, 2, 4, 2, 1)
assert client.counts(validation) == (1, 2, 4, 4, 0)
loss, accuracy = client.means(training)
assert math.isclose(loss, math.log(2), rel_tol=1e-6) and accuracy == 0.5
assert client.means(validation)[0] < loss and client.means(validation)[1] == 1.0

training["loss"] = 1.5
assert client.means(training) == (1.5, 0.5)
for invalid in (False, 1, "1.0"):
  training["loss"] = invalid
  try:
    client.means(training)
  except TypeError as error:
    assert "loss" in str(error)
  else:
    raise AssertionError("coerced a stale loss")
del validation["tokens"]
try:
  client.counts(validation)
except KeyError as error:
  assert error.args == ("tokens",)
else:
  raise AssertionError("missing tokens")
