"""Run one Python client against a reference and each Goo training wheel."""

from copy import deepcopy
import gc
from importlib.metadata import requires
from itertools import islice
from pathlib import Path
import sys
from types import MappingProxyType, SimpleNamespace
from unittest.mock import patch
import weakref

import torch
from torch import nn
from torch.nn import functional
from torch.utils.data import DataLoader

installed = sys.argv[1] == "--installed"
if not installed:
  sys.path.insert(0, str(Path(sys.argv[1]).resolve()))
import causal_epoch as goo

if installed:
  assert Path(goo.__file__).is_relative_to(sys.prefix)
  assert requires("causal_epoch") == ["torch"]
sys.path.insert(0, str(Path(__file__).resolve().parent))
from transformer_reference import exact
from causal_epoch_errors import check_inputs, interrupted

torch.set_num_threads(1)


class Predictor(nn.Module):
  """An independent recurrent model. The Goo trainer has no knowledge of its layers."""
  def __init__(self):
    super().__init__()
    self.embed = nn.Embedding(19, 8).requires_grad_(False)
    self.features = nn.GRU(8, 11, batch_first=True)
    self.projection = nn.Linear(11, 38)
    self.embed.eval()

  def forward(self, *, input_ids, attention_mask, position_ids, output_kind):
    assert not self.embed.training
    assert torch.is_grad_enabled() == self.training
    hidden = self.embed(input_ids) + 0.01 * position_ids.unsqueeze(-1)
    hidden, _ = self.features(hidden * attention_mask.unsqueeze(-1))
    logits = self.projection(hidden)[:, :, ::2]
    assert not logits.is_contiguous()
    if output_kind == "raw":
      return logits
    values = dict(logits=logits, loss=None)
    return values if output_kind == "mapping" else SimpleNamespace(**values)


def prepare(rows):
  width = max(len(ids) for _, ids in rows)
  index = rows[0][0] // 2
  inputs = torch.zeros(len(rows), 2 * width, dtype=torch.long)[:, ::2]
  labels = torch.full_like(inputs, -100)
  mask = torch.zeros_like(inputs, dtype=[torch.bool, torch.int32, torch.long][index % 3])
  for i, (number, ids) in enumerate(rows):
    at = width - len(ids) if number % 2 else 0
    sl = slice(at, at + len(ids))
    mask[i, sl] = 1
    inputs[i, sl] = torch.tensor(ids)
    # Labels outside the mask and at the first valid token are intentionally
    # plausible IDs. Scoring them would give a different objective.
    labels[i] = 18
    labels[i, sl] = inputs[i, sl]
    labels[i, at + 1] = -100
    if index == 1:
      labels[i] = -100
  return MappingProxyType(dict(input_ids=inputs, attention_mask=mask, labels=labels,
    position_ids=mask.long().cumsum(1), output_kind=["raw", "mapping", "object"][index % 3]))


def reference_batch(model, row):
  x = dict(row)
  labels = x.pop("labels")[:, 1:].clone()
  mask = x["attention_mask"].bool()
  labels[~mask[:, :-1]] = -100
  labels[~mask[:, 1:]] = -100
  output = model(**x)
  if isinstance(output, dict):
    output = output["logits"]
  logits = getattr(output, "logits", output)[:, :-1]
  if logits.dtype != torch.float64:
    logits = logits.float()
  loss = functional.cross_entropy(logits.reshape(-1, 19), labels.reshape(-1), reduction="sum")
  hits = int(logits.argmax(-1).eq(labels).sum())
  counts = (len(labels), int(labels.ne(-100).sum()), hits, loss.item())
  return counts, loss, logits, labels


def summary(records, updates):
  rows, tokens, correct, _ = map(sum, zip(*records))
  # Use the same streaming addition order on every Python version.
  loss = 0.
  for record in records:
    loss += record[3]
  return dict(batches=len(records), rows=rows, tokens=tokens, correct=correct,
    loss=loss / tokens, accuracy=correct / tokens, updates=updates)


class PythonLoop:
  @staticmethod
  def train_epoch(model, optimizer, batches, accumulate, max_grad_norm, scheduler, on_update):
    iterator = iter(batches)
    records = []
    steps = 0
    while group := list(islice(iterator, accumulate)):
      optimizer.zero_grad(set_to_none=True)
      for row in group:
        stats, loss, _, _ = reference_batch(model, row)
        records.append(stats)
        loss.backward()
      steps += 1
      report = summary(records[-len(group):], steps)
      for param in model.parameters():
        if param.grad is not None:
          param.grad.div_(report["tokens"])
      if max_grad_norm:
        nn.utils.clip_grad_norm_(model.parameters(), max_grad_norm, error_if_nonfinite=True)
      optimizer.step()
      scheduler.step()
      on_update(report)
    optimizer.zero_grad(set_to_none=True)
    return summary(records, steps)

  @staticmethod
  @torch.no_grad()
  def evaluate(model, batches, on_batch):
    flags = [(part, part.training) for part in model.modules()]
    model.eval()
    records = []
    for row in batches:
      stats, _, logits, labels = reference_batch(model, row)
      records.append(stats)
      on_batch(logits, labels)
    for part, training in flags:
      part.training = training
    return summary(records, 0)


def client(loop, dtype, limit):
  torch.manual_seed(76)
  train = [[1, 2, 3, 4, 5], [2, 3, 5], [6, 7, 8], [6, 8, 9, 10],
    [2, 7, 8, 9], [1, 12, 15, 10, 5, 4], [2, 3, 4], [9, 2, 3], [1, 3, 7, 2]]
  valid = [[2, 3, 8], [8, 1, 2, 5, 9], [6, 3, 4], [5, 2, 3, 8, 13], [9, 3, 8, 2]]

  def loader(data):
    return DataLoader(list(enumerate(data)), batch_size=2, collate_fn=prepare)

  model = Predictor().to(dtype)
  optimizer = torch.optim.AdamW([
    dict(params=model.features.parameters(), lr=0.01),
    dict(params=model.projection.parameters(), lr=0.02),
  ])
  scheduler = torch.optim.lr_scheduler.StepLR(optimizer, step_size=2, gamma=0.8)
  snapshots = []
  epochs = []

  def gradients():
    return [None if p.grad is None else p.grad.clone() for p in model.parameters()]

  for epoch in range(3):
    observed = []

    def streaming():
      for index, row in enumerate(loader(train)):
        assert len(observed) == index // 2
        saved = deepcopy(dict(row))
        yield row
        exact(saved, dict(row))

    def after_step(report):
      assert type(report) is dict
      assert report["updates"] == len(observed) + 1
      assert scheduler.last_epoch == len(snapshots) + 1
      observed.append(report["tokens"])
      before = gradients()
      assert any(g is not None for g in before)
      if limit:
        norm = torch.linalg.vector_norm(torch.cat([g.flatten() for g in before if g is not None]))
        assert norm.item() <= limit + 1e-6
      seen = []

      def on_batch(logits, labels):
        assert not model.training and not torch.is_grad_enabled()
        assert not logits.requires_grad and not labels.requires_grad
        seen.append((logits.clone(), labels.clone()))

      evaluation = loop.evaluate(model, loader(valid), on_batch=on_batch)
      exact(before, gradients())
      assert model.training and not model.embed.training
      assert torch.is_grad_enabled()
      snapshots.append(deepcopy((report, model.state_dict(), before, optimizer.state_dict(),
        scheduler.state_dict(), seen, evaluation)))
      report.clear()
      return False

    report = loop.train_epoch(model, optimizer, streaming(), accumulate=2,
      max_grad_norm=limit, scheduler=scheduler, on_update=after_step)
    assert observed == [4, 8, 2]
    assert report["rows"] == 9 and report["batches"] == 5 and report["updates"] == 3
    assert all(g is None for g in gradients())
    epochs.append(report)
  return epochs, snapshots


def run_guide(name):
  path = Path(__file__).resolve().parents[1] / "rfcs" / name
  source = path.read_text(encoding="utf-8").split("```python\n")[1].split("```")[0]
  scope = {}
  exec(compile(source, str(path), "exec"), scope)
  return scope


def parameter_views():
  scope = run_guide("0276-causal-epoch-parameters.md")
  model, rows = scope["model"], scope["rows"]
  model.frozen = nn.Parameter(torch.ones(1), requires_grad=False)
  embedding = model.table
  output = nn.Linear(4, 4, bias=False)
  model.table = nn.Sequential(embedding, output)
  # The first group starts with a later layer. Include a trainable
  # but unused weight and a frozen one in different groups.
  order = [output.weight, model.unused, model.frozen, embedding.weight]
  optimizer = torch.optim.AdamW([dict(params=order[:2]), dict(params=order[2:])])
  original = [group["params"] for group in optimizer.param_groups]
  calls = []
  clip = nn.utils.clip_grad_norm_

  def inspect(params, limit, **kwargs):
    assert all(a is b for a, b in zip(params, order, strict=True))
    assert limit == 0.15 and kwargs["error_if_nonfinite"]
    grads = [p.grad for p in params]
    assert [g is None for g in grads] == [False, True, True, False]
    calls.append(grads)
    return clip(params, limit, **kwargs)

  def after(report):
    assert len(calls) == report["updates"]
    assert all(p.grad is g for p, g in zip(order, calls[-1], strict=True))

  with patch.object(nn.utils, "clip_grad_norm_", inspect):
    result = goo.train_epoch(model, optimizer, iter(rows * 2), max_grad_norm=0.15, on_update=after)
  assert len(calls) == result["updates"] == 2
  assert calls[0][0] is not calls[1][0] and calls[0][-1] is not calls[1][-1]
  for group, saved in zip(optimizer.param_groups, original, strict=True):
    assert group["params"] is saved
  assert model.unused not in optimizer.state and model.frozen not in optimizer.state
  assert all(p.grad is None for p in order)


def custom_groups():
  scope = run_guide("0283-optimizer-parameter-identity.md")
  model, optimizer, rows = scope["model"], scope["optimizer"], scope["rows"]
  weight = model.table.weight
  reference = deepcopy(model)
  frozen = []
  reads = []
  gradients = []

  # Only the model iterator holds this frozen weight until setup checks it.
  def parameters():
    extra = nn.Parameter(torch.zeros(1), requires_grad=False)
    frozen.append(weakref.ref(extra))
    yield extra
    yield weight

  class Group:
    def __getitem__(self, key):
      reads.append(key)
      assert key == "params"
      assert frozen[0]() is not None
      return iter([frozen[0](), weight])

  def replace_grad(p):
    p.grad = p.grad.clone()
    gradients.append(p.grad)

  def compare(report):
    assert weight.grad is gradients[report["updates"] - 1]
    assert frozen[0]().grad is None
    ids = rows[0]["input_ids"]
    reference.zero_grad(set_to_none=True)
    scores = reference(ids)[:, :-1].reshape(-1, 4)
    functional.cross_entropy(scores, ids[:, 1:].flatten()).backward()
    expected = reference.table.weight
    exact(weight.grad, expected.grad)
    with torch.no_grad():
      expected.add_(expected.grad, alpha=-0.1)
    exact(weight, expected)

  optimizer.param_groups = iter([Group()])
  with patch.object(model, "parameters", parameters), weight.register_post_accumulate_grad_hook(replace_grad):
    report = goo.train_epoch(model, optimizer, rows * 2, on_update=compare)
  assert reads == ["params"] and len(frozen) == 1
  assert report["updates"] == len(gradients) == 2 and gradients[0] is not gradients[1]
  assert weight.grad is None
  gc.collect()
  assert frozen[0]() is None


def batch_identity(loop):
  # A mapping can have observable reads. Compare the effect of dict(row)
  # with the Python loop as well as the objects visible to the model.
  reads = []
  events = []

  class Batch(dict):
    def __iter__(self):
      return super().__iter__()

    def __getitem__(self, key):
      reads.append(key)
      return super().__getitem__(key)

  torch.manual_seed(82)
  model = Predictor()
  optimizer = torch.optim.SGD(model.parameters(), lr=0.1)
  scheduler = torch.optim.lr_scheduler.StepLR(optimizer, step_size=1)
  original = dict(prepare([(0, [1, 2, 3, 4])]), context={"events": events})
  row = Batch(original)

  def inspect(module, args, kwargs):
    assert not args and kwargs.keys() == original.keys() - {"labels"}
    for key, item in kwargs.items():
      assert item is original[key]
    kwargs.pop("context")["events"].append("forward")

  def update(report):
    assert events == ["forward"]
    assert row.keys() == original.keys()
    for key, item in row.items():
      assert item is original[key]
    events.append("update")
    report.clear()

  with model.register_forward_pre_hook(inspect, with_kwargs=True):
    result = loop.train_epoch(model, optimizer, iter([row]), 1, 0., scheduler, update)
  assert events == ["forward", "update"] and result["updates"] == 1
  assert reads == list(original)
  return reads, result, model.state_dict()


def token_weighting():
  # A single concatenation in Python checks the objective independently
  # of the order of gradient accumulation in the compiled loop.
  torch.manual_seed(81)
  model = nn.Embedding(11, 11).double()
  reference = deepcopy(model)
  batches = [
    dict(input_ids=torch.tensor([[1, 2, 3, 4, 5], [7, 8, 9, 3, 1]]),
      labels=torch.tensor([[0, -100, 3, -100, 5], [-100, 8, 9, 3, -100]])),
    dict(input_ids=torch.tensor([[5, 7]])),
  ]

  class Lookup(nn.Module):
    def __init__(self, table):
      super().__init__()
      self.table = table

    def forward(self, input_ids):
      return self.table(input_ids)

  expected = torch.optim.SGD(reference.parameters(), lr=0.4)
  logits = reference(torch.tensor([2, 4, 7, 8, 9, 5]))
  loss = functional.cross_entropy(logits, torch.tensor([3, 5, 8, 9, 3, 7]))
  loss.backward()
  expected.step()
  optimizer = torch.optim.SGD(model.parameters(), lr=0.4)
  result = goo.train_epoch(Lookup(model), optimizer, batches, accumulate=3)
  assert result["tokens"] == 6 and result["updates"] == 1
  assert abs(result["loss"] - loss.item()) < 1e-14
  torch.testing.assert_close(model.weight, reference.weight, rtol=1e-14, atol=1e-14)


run_guide("0280-causal-epoch-reporters.md")
parameter_views()
custom_groups()
exact(batch_identity(goo), batch_identity(PythonLoop))
token_weighting()
for dtype, limit in [(torch.float32, 0.08), (torch.float64, 0.)]:
  expected = client(PythonLoop, dtype, limit)
  actual = client(goo, dtype, limit)
  exact(actual, expected)
  print(goo.__file__, dtype, "9 updates, gradients, moments, scheduler and validation matched", flush=True)

check_inputs(goo)
interrupted(goo)
print("invalid batches, mixed modes, interrupted training and validation passed")
