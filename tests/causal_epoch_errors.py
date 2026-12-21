"""Failures may interrupt an update, and validation may be nested in training."""

from copy import deepcopy
from types import SimpleNamespace
from unittest.mock import patch

import torch
from torch import nn

from transformer_reference import exact


class Table(nn.Module):
  def __init__(self, sparse=False):
    super().__init__()
    self.embedding = nn.Embedding(6, 6, sparse=sparse)
    self.embedding.eval()
    self.output = lambda logits: logits
    self.eval_error = None

  def train(self, mode=True):
    super().train(mode)
    if not mode and self.eval_error is not None:
      raise self.eval_error
    return self

  def forward(self, input_ids, attention_mask=None):
    return self.output(self.embedding(input_ids))


def reject(kind, run, message=""):
  try:
    run()
  except kind as error:
    assert message in str(error), (message, str(error))
    return error
  raise AssertionError(f"expected {kind} with {message}")


def check_inputs(api):
  model = Table()
  ids = torch.tensor([[2, 3, 4], [1, 4, 2]])
  valid = dict(input_ids=ids)
  blank = dict(valid, labels=torch.full_like(ids, -100))
  validate = lambda rows: api.evaluate(model, iter(rows))
  assert validate([valid])["tokens"] == 4
  assert validate([blank, valid])["tokens"] == 4
  reject(ValueError, lambda: validate([]), "scored target")
  reject(ValueError, lambda: validate([blank]), "scored target")
  for invalid in [None, [], 7]:
    reject(ValueError, lambda: validate([invalid]), "mapping")
  for invalid in [None, ids.float(), ids.int(), ids[0], ids[:, :1], ids[:0], -ids,
    ids.to_sparse(), ids.to("meta")]:
    reject(ValueError, lambda: validate([dict(input_ids=invalid)]), "input_ids")
  for labels in [None, ids.float(), ids.int(), ids[0], ids[:, :-1], ids.to_sparse(), ids.to("meta")]:
    reject(ValueError, lambda: validate([dict(valid, labels=labels)]), "labels")
  for labels in [-ids, ids + 6, ids - 120]:
    reject(ValueError, lambda: validate([dict(valid, labels=labels)]), "vocabulary")
  for mask in [None, ids.float(), ids, -ids, ids[0], ids[:, 1:], ids.to_sparse(), ids.to("meta")]:
    reject(ValueError, lambda: validate([dict(valid, attention_mask=mask)]), "attention_mask")
  for invalid in [object(), dict(scores=ids), ids, ids.float(), ids.float().unsqueeze(0),
    torch.zeros(2, 3, 0), torch.zeros(2, 3, 6, device="meta"), torch.zeros(2, 3, 6).to_sparse()]:
    model.output = lambda x: invalid
    reject(ValueError, lambda: validate([valid]), "logits")
  model.output = lambda x: x * float("nan")
  reject(ValueError, lambda: validate([valid]), "nonfinite")
  for dtype in (torch.float16, torch.bfloat16):
    model.output = lambda x: x.to(dtype)
    scores = []
    api.evaluate(model, [valid], on_batch=lambda logits, y: scores.append(logits))
    assert len(scores) == 1 and scores[0].dtype == torch.float32

  model.output = lambda x: x
  optimizer = torch.optim.SGD(model.parameters(), lr=0.01)
  train = lambda rows, **options: api.train_epoch(model, optimizer, rows, **options)
  with patch.object(model, "parameters", return_value=iter([object()])):
    with patch.object(optimizer, "zero_grad") as reset:
      rows = iter([valid])
      reject(TypeError, lambda: train(rows), "ModelParameter")
      assert next(rows) is valid
      reset.assert_not_called()
  for options, message in [
    (dict(accumulate=0), "accumulate"), (dict(accumulate=-1), "accumulate"),
    (dict(max_grad_norm=-1.), "max_grad_norm"), (dict(max_grad_norm=float("nan")), "max_grad_norm"),
    (dict(max_grad_norm=float("inf")), "max_grad_norm"),
    (dict(scheduler=3), "scheduler"), (dict(on_update=3), "on_update"),
  ]:
    reject(ValueError, lambda: train([valid], **options), message)
  reject(ValueError, lambda: api.evaluate(model, [valid], on_batch="no"), "on_batch")
  reject(ValueError, lambda: train([]), "scored target")
  reject(ValueError, lambda: train([blank]), "scored target")
  foreign = torch.optim.SGD(Table().parameters(), lr=1.)
  reject(ValueError, lambda: api.train_epoch(model, foreign, [valid]), "distinct")
  optimizer.param_groups[0]["params"].append(model.embedding.weight)
  reject(ValueError, lambda: train([valid]), "distinct")
  optimizer.param_groups[0]["params"].pop()
  model.extra = nn.Parameter(torch.ones(1))
  reject(ValueError, lambda: train([valid]), "all trainable")
  del model.extra
  with torch.no_grad():
    reject(ValueError, lambda: train([valid]), "gradients enabled")
  model.eval()
  reject(ValueError, lambda: train([valid]), "training model")
  model.train()
  reject(ValueError, lambda: train([valid, blank, blank], accumulate=2), "scored target")
  assert model.embedding.weight.grad is None
  sparse = Table(sparse=True)
  optimizer = torch.optim.SGD(sparse.parameters(), lr=0.01)
  reject(ValueError, lambda: api.train_epoch(sparse, optimizer, [valid]), "dense gradients")
  assert sparse.embedding.weight.grad is None


def interrupted(api):
  failure = LookupError("interrupted")
  valid = dict(input_ids=torch.tensor([[2, 3, 4]]))

  def abort(*args):
    raise failure

  def interrupted_rows():
    yield valid
    abort()

  for phase in ("loader", "model", "backward", "scheduler", "callback", "optimizer", "labels", "norm"):
    model = Table()
    optim = torch.optim.AdamW(model.parameters(), lr=0.01)
    before = deepcopy(model.state_dict())
    weight = model.embedding.weight
    rows = [valid, valid]
    options = dict(accumulate=2)
    if phase == "loader":
      rows = interrupted_rows()
    elif phase == "model":
      model.output = abort
    elif phase == "backward":
      weight.register_hook(abort)
    elif phase == "scheduler":
      options["scheduler"] = SimpleNamespace(step=abort)
    elif phase == "callback":
      options["on_update"] = abort
    elif phase == "optimizer":
      optim.step = abort
    elif phase == "labels":
      rows[-1] = dict(valid, labels=torch.tensor([[0, 1, -2]]))
    elif phase == "norm":
      weight.register_hook(lambda grad: torch.full_like(grad, float("inf")))
    run = lambda: api.train_epoch(model, optim, rows, **options)
    if phase == "labels":
      reject(ValueError, run, "vocabulary")
    elif phase == "norm":
      reject(RuntimeError, run, "non-finite")
    else:
      assert reject(LookupError, run) is failure
      failure.__traceback__ = None
    assert weight.grad is None
    assert model.training and not model.embedding.training
    assert torch.is_grad_enabled()
    if phase in ("scheduler", "callback"):
      assert optim.state[weight]["step"].item() == 1
    else:
      assert not optim.state
      exact(model.state_dict(), before)

  for phase in ("train", "loader", "model", "callback"):
    model = Table()
    value = torch.ones_like(model.embedding.weight)
    model.embedding.weight.grad = value
    rows = [valid]
    options = {}
    if phase == "train":
      model.eval_error = failure
    elif phase == "loader":
      rows = interrupted_rows()
    elif phase == "model":
      model.output = abort
    elif phase == "callback":
      options["on_batch"] = abort
    assert reject(LookupError, lambda: api.evaluate(model, rows, **options)) is failure
    failure.__traceback__ = None
    assert torch.is_grad_enabled()
    assert model.embedding.weight.grad is value
    assert model.training and not model.embedding.training
  assert api.evaluate(Table(), [valid])["tokens"] == 2
