"""Failures may interrupt an update, and validation may be nested in training."""

from copy import deepcopy
import gc
from types import SimpleNamespace
from unittest.mock import patch
import weakref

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


def detached_inputs(api, model, valid):
  original = torch.Tensor.detach
  detached = []
  seen = []

  def trace(value):
    item = original(value)
    detached.append(item)
    return item

  def observe(logits, targets, /):
    assert logits is detached[-2] and targets is detached[-1]
    seen.append((logits, targets))
    return False

  with patch.object(torch.Tensor, "detach", trace):
    total = api.evaluate(model, [valid, valid], on_batch=observe)
  assert len(seen) == total["batches"] == 2
  assert api.evaluate(model, [valid, valid], on_batch=None) == total

  def stale(value):
    return "bad target" if value.dtype == torch.int64 else original(value)

  rows = iter([valid, valid])
  with patch.object(torch.Tensor, "detach", stale):
    reject(TypeError, lambda: api.evaluate(model, rows, observe), "torch.Tensor")
  assert next(rows) is valid and len(seen) == 2
  assert model.training and not model.embedding.training
  assert torch.is_grad_enabled()


def reporter_lifetimes(api, valid):
  references = []
  model = Table()
  optimizer = torch.optim.SGD(model.parameters(), lr=0.01)

  class Reporter:
    def __init__(self, stop):
      self.stop = stop

    def __call__(self, *values):
      references.extend(weakref.ref(item) for item in values if torch.is_tensor(item))
      if self.stop:
        raise LookupError("stop reporting")
      return self

  for interrupted in (False, True):
    reporter = Reporter(interrupted)
    references.append(weakref.ref(reporter))
    for run in (
      lambda: api.evaluate(model, [valid], on_batch=reporter),
      lambda: api.train_epoch(model, optimizer, [valid], on_update=reporter),
    ):
      if interrupted:
        reject(LookupError, run, "stop reporting")
      else:
        run()
    del reporter
  gc.collect()
  assert len(references) == 6 and all(ref() is None for ref in references)


def optimizer_groups(api, valid):
  model = Table()
  weight = model.embedding.weight
  original = weight.grad = torch.ones_like(weight)

  def check(groups, kind, message):
    # No zero_grad or step. A bad group must fail before either is needed.
    optimizer = SimpleNamespace(param_groups=iter(groups))
    rows = iter([valid])
    error = reject(kind, lambda: api.train_epoch(model, optimizer, rows), message)
    assert next(rows) is valid and weight.grad is original
    return error

  distinct = "expected distinct optimizer parameters from this model"
  for foreign in (object(), None, [], weight.detach(), nn.Parameter(weight.detach())):
    check([{"params": [foreign]}], ValueError, distinct)
  check([{"params": [weight]}, {"params": [weight]}], ValueError, distinct)
  check([{"params": []}], ValueError, "all trainable")
  check([{}], KeyError, "params")
  check([{"params": None}], TypeError, "iterable")
  failure = LookupError("reading group")

  class Broken:
    def __getitem__(self, key):
      assert key == "params"
      raise failure

  def broken_items():
    yield weight
    raise failure

  for group in (Broken(), {"params": broken_items()}):
    assert check([group], LookupError, "reading group") is failure
    failure.__traceback__ = None
  weight.requires_grad_(False)
  check([{"params": [weight]}], ValueError, "all trainable")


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
  detached_inputs(api, model, valid)
  reporter_lifetimes(api, valid)
  optimizer_groups(api, valid)
  optimizer = torch.optim.SGD(model.parameters(), lr=0.01)
  train = lambda rows, **options: api.train_epoch(model, optimizer, rows, **options)
  rows = iter([valid])
  with patch.object(optimizer, "zero_grad") as reset:
    reject(ValueError, lambda: train(rows, on_update=False), "on_update must be callable")
    reset.assert_not_called()
  reject(ValueError, lambda: api.evaluate(model, rows, on_batch="no"), "on_batch must be callable")
  assert next(rows) is valid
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
    (dict(scheduler=3), "scheduler"),
  ]:
    reject(ValueError, lambda: train([valid], **options), message)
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
      rows = iter([valid, valid, valid])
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
    if phase == "callback":
      assert next(rows) is valid and next(rows, None) is None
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
      rows = iter([valid, valid])
      options["on_batch"] = abort
    assert reject(LookupError, lambda: api.evaluate(model, rows, **options)) is failure
    if phase == "callback":
      assert next(rows) is valid and next(rows, None) is None
    failure.__traceback__ = None
    assert torch.is_grad_enabled()
    assert model.embedding.weight.grad is value
    assert model.training and not model.embedding.training
  assert api.evaluate(Table(), [valid])["tokens"] == 2
