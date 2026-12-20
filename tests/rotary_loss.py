"""Check position chunks independently of the Goo decoder and training loop."""

from copy import deepcopy
import gc
from unittest.mock import patch
import weakref

import torch
from torch import nn
from torch.nn import functional


class Table(nn.Module):
  def __init__(self, vocab=19):
    super().__init__()
    self.table = nn.Embedding(vocab, 13)
    self.head = nn.Linear(13, vocab)
    self.parts = []
    self.inputs = []
    self.encodes = 0
    self.returned = []

  def forward_hidden(self, input_ids, offset, attention_mask=None):
    self.encodes += 1
    return self.table(input_ids) + offset

  def project(self, hidden):
    assert hidden.ndim == 2
    self.parts.append(len(hidden))
    self.inputs.append(hidden.detach().clone())
    out = self.head(hidden)
    self.returned.append(weakref.ref(out))
    return out

  def forward(self, input_ids, offset, attention_mask=None):
    raise AssertionError("chunked loss called the full forward")


def reject(error, message, action):
  try:
    action()
  except error as failure:
    assert message in str(failure), (message, failure)
  else:
    raise AssertionError(f"expected {error.__name__} with {message}")


def compare(api, device, mode, chunk, selected):
  torch.manual_seed(233)
  model = Table().to(device, torch.float64)
  if mode == "tied":
    model.head.weight = model.table.weight
  elif mode == "head":
    model.table.requires_grad_(False)
  elif mode == "decoder":
    model.head.requires_grad_(False)
  oracle = deepcopy(model)
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.002)
  control = torch.optim.AdamW(oracle.parameters(), lr=0.002)
  scheduler = torch.optim.lr_scheduler.StepLR(optimizer, 1)
  reference_scheduler = torch.optim.lr_scheduler.StepLR(control, 1)
  ids = torch.randint(19, (11, 3), device=device).T
  mask = torch.ones_like(ids)
  mask[0, :2] = 0
  mask[1, 4:6] = 0
  mask[2, -2:] = 0
  labels = (ids * 7 + 2) % 19
  labels[:, 3] = -100
  labels[0, 2] = 1000
  batch = dict(input_ids=ids, attention_mask=mask, labels=labels, offset=0.125)
  empty = dict(batch, labels=torch.full_like(ids, -100))
  targets = labels[:, 1:].clone()
  targets[~(mask[:, :-1].bool() & mask[:, 1:].bool())] = -100
  scores = oracle.head(oracle.table(ids) + batch["offset"])[:, :-1]
  loss = functional.cross_entropy(scores.reshape(-1, 19), targets.reshape(-1))
  loss.backward()
  control.step()
  reference_scheduler.step()
  seen = []

  def verify(report):
    seen.append(report.copy())
    assert report["batches"] == 2 and report["rows"] == 6
    assert report["tokens"] == int((targets != -100).sum())
    assert report["correct"] == int((scores.argmax(-1) == targets).sum())
    assert scheduler.last_epoch == 1
    torch.testing.assert_close(report["loss"], loss.item(), rtol=1e-12, atol=1e-12)
    for name, p in model.named_parameters():
      torch.testing.assert_close(p.grad, oracle.get_parameter(name).grad, rtol=1e-11, atol=1e-12)

  options = dict(loss_chunk_size=chunk, project_targets_only=selected)

  def expected_states():
    hidden = (model.table(ids) + batch["offset"])[:, :-1]
    return hidden[targets != -100] if selected else hidden.flatten(0, 1)

  with torch.no_grad():
    before = expected_states()
  report = api.train_epoch(model, optimizer, [empty, batch], accumulate=3,
    scheduler=scheduler, on_update=verify, **options)
  assert seen == [report]
  torch.testing.assert_close(model.state_dict(), oracle.state_dict(), rtol=1e-11, atol=1e-12)
  torch.testing.assert_close(optimizer.state_dict(), control.state_dict(), rtol=1e-11, atol=1e-12)
  model.head.eval()
  with torch.no_grad():
    after = expected_states()
  evaluated = api.evaluate(model, [batch], **options)
  assert model.training and not model.head.training
  assert evaluated["tokens"] == report["tokens"]
  assert all(p.grad is None for p in model.parameters())
  assert model.encodes == 3
  # The ignored batch before the scored batch contributes no projections
  # in selected mode. Every other state must arrive in row order.
  expected = [before, after] if selected else [before, before, after]
  count = len(before)
  assert model.parts == [min(chunk, count - start) for start in range(0, count, chunk)] * len(expected)
  torch.testing.assert_close(torch.cat(model.inputs), torch.cat(expected), atol=0, rtol=0)
  gc.collect()
  assert all(ref() is None for ref in model.returned)


def failures(api, device, selected):
  def unread():
    raise AssertionError("consumed the loader before validating the options")
    yield

  ids = torch.tensor([[3, 1, 2, 0, 4]], device=device)
  row = dict(input_ids=ids, offset=0.0)
  model = Table().to(device)
  optimizer = torch.optim.SGD(model.parameters(), lr=1.)
  saved = deepcopy(model.state_dict())

  options = dict(loss_chunk_size=2, project_targets_only=selected)

  def train():
    api.train_epoch(model, optimizer, [row], **options)

  def evaluate():
    api.evaluate(model, [row], **options)

  reject(ValueError, "nonnegative", lambda: api.train_epoch(model, optimizer, unread(), loss_chunk_size=-1))
  reject(ValueError, "nonnegative", lambda: api.evaluate(model, unread(), loss_chunk_size=-1))
  reject(ValueError, "on_batch", lambda: api.evaluate(model, unread(), print, **options))
  reject(ValueError, "loss_chunk_size", lambda: api.evaluate(model, unread(), project_targets_only=True))
  reject(ValueError, "loss_chunk_size",
    lambda: api.train_epoch(model, optimizer, unread(), project_targets_only=True))
  reject(ValueError, "forward_hidden", lambda: api.evaluate(nn.Identity(), unread(), **options))
  original = model.forward_hidden
  for bad in (ids, torch.zeros(1, 5, 0, device=device), torch.zeros(5, 13, device=device),
      torch.zeros(1, 5, 1, device="meta"), None):
    model.forward_hidden = lambda **kw: bad
    reject(ValueError, "forward_hidden", train)
  model.forward_hidden = original
  project = model.project
  for bad in (ids, torch.zeros(2, 0, device=device), torch.zeros(3, 19, device=device),
      torch.zeros(2, 19, device="meta"), None):
    model.project = lambda h: bad
    reject(ValueError, "project", evaluate)
    assert model.training

  def broken(operation):
    model.parts.clear()

    def projection(hidden):
      if model.parts:
        return operation(hidden)
      return project(hidden)

    model.project = projection

  broken(lambda h: model.head(h)[:, :10])
  reject(ValueError, "changed the vocabulary", train)
  assert all(p.grad is None for p in model.parameters())
  broken(lambda h: model.head(h) * float("nan"))
  reject(ValueError, "nonfinite", train)
  assert all(p.grad is None for p in model.parameters())
  broken(lambda h: model.head(h.detach()))
  reject(ValueError, "discarded", train)
  assert all(p.grad is None for p in model.parameters())

  def interrupted(hidden):
    raise LookupError("late interruption")

  broken(interrupted)
  reject(LookupError, "late interruption", train)
  assert all(p.grad is None for p in model.parameters())
  model.head.eval()
  reject(LookupError, "late interruption", evaluate)
  assert model.training and not model.head.training
  model.project = project
  row["labels"] = ids.clone()
  for invalid in (-1, 19):
    row["labels"][0, -1] = invalid
    reject(ValueError, "outside", train)
  row["labels"].fill_(-100)
  reject(ValueError, "scored target", train)
  reject(ValueError, "scored target", evaluate)
  assert all(p.grad is None for p in model.parameters())
  torch.testing.assert_close(model.state_dict(), saved, rtol=0, atol=0)


def projection_lifetime(api, device):
  # Count weak references at the points where another vocabulary-sized
  # tensor is about to be allocated. A tiny head exercises the same path.
  class Probe(Table):
    def project(self, hidden):
      assert all(ref() is None for ref in self.returned), "overlapping projections"
      return super().project(hidden)

  model = Probe().to(device)
  optimizer = torch.optim.SGD(model.parameters(), lr=0.)
  rows = [dict(input_ids=torch.ones((2, 33), dtype=torch.long, device=device), offset=0.)]
  original = torch.Tensor.backward
  observed = []

  def backward(value, *args, **kwargs):
    if value.ndim == 0:
      observed.append(sum(ref() is not None for ref in model.returned))
    return original(value, *args, **kwargs)

  with patch.object(torch.Tensor, "backward", backward):
    api.train_epoch(model, optimizer, rows, loss_chunk_size=8)
  assert observed == [0] * 8, observed
  api.evaluate(model, rows, loss_chunk_size=8)
  api.score_completions(model, rows, loss_chunk_size=8)
  assert len(model.returned) == 24 and all(ref() is None for ref in model.returned)


def check_chunks(api, device):
  projection_lifetime(api, device)
  for selected in (False, True):
    for mode, size in [("all", 1), ("head", 8), ("decoder", 100), ("tied", 7)]:
      compare(api, device, mode, size, selected)
    failures(api, device, selected)
  print(device, "all and selected positions, tied and frozen weights, masks, cleanup and observers passed")
