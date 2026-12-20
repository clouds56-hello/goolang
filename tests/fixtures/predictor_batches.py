"""Pass live tensor dictionaries from a PyTorch loader to a Goo client."""

import torch
from torch.utils.data import DataLoader

import client

torch.set_num_threads(1)
torch.manual_seed(42)
rows = [torch.tensor(x) for x in [[0, 7, 4], [8, 9], [1, 0], [5, 0, 7, 0], [0, 0, 0]]]
order = [3, 0, 2, 4, 1]


def batches(collate):
  return DataLoader(rows, batch_size=2, sampler=order, collate_fn=collate)


def compare(dtype):
  model = client.make_predictor().to(dtype=dtype)
  prepared = []
  seen = []
  events = []

  def prepare(group):
    batch = client.prepare(group)
    prepared.append(batch)
    return batch

  def scale(layer, args, result):
    events.append(layer)
    return {"logits": result["logits"] * 2}

  def receive(ids, mask, logits):
    batch = prepared[-1]
    assert ids is batch["input_ids"] and mask is batch["attention_mask"]
    assert mask.dtype == torch.bool and mask.shape == ids.shape
    for row, keep in zip(ids, mask, strict=True):
      source = rows[order[len(seen)]]
      assert torch.equal(keep, torch.arange(len(row)) < len(source))
      assert torch.equal(row[keep], source)
      assert not row[~keep].any()
      seen.append(source)
    reference = model.forward(**batch)["logits"] * 2
    assert torch.equal(logits, reference)
    params = tuple(model.parameters())
    actual = torch.autograd.grad(logits.square().sum(), params)
    expected = torch.autograd.grad(reference.square().sum(), params)
    assert all(torch.equal(a, b) for a, b in zip(actual, expected, strict=True))
    return True

  loader = batches(prepare)
  handle = model.register_forward_hook(scale)
  try:
    assert client.visit(model, loader, receive) == 3
    assert len(seen) == len(order)
    assert events == [model] * 3
    assert [b["input_ids"].size(0) for b in prepared] == [2, 2, 1]
    prepared.clear()
    events.clear()
    assert client.visit(model, loader, lambda *_: False) == 1
    assert len(prepared) == 1 and events == [model]
  finally:
    handle.remove()

  prepared.clear()
  assert client.first(loader) is prepared[0] and len(prepared) == 1
  empty = DataLoader([], batch_size=2, collate_fn=prepare)
  assert client.first(empty) is None
  assert client.visit(model, empty, receive) == 0
  assert len(prepared) == 1


compare(torch.float32)
compare(torch.float64)

model = client.make_predictor()
events = []
handle = model.register_forward_pre_hook(lambda *args: events.append("called"))
try:
  for invalid, failure in [
    ([], TypeError),
    ({}, KeyError),
    ({"input_ids": 1}, TypeError),
    ({"input_ids": rows[0], "attention_mask": False}, TypeError),
  ]:
    try:
      client.visit(model, batches(lambda _: invalid), lambda *_: True)
    except failure:
      pass
    else:
      raise AssertionError("invalid batch reached the predictor")
    assert events == []
finally:
  handle.remove()

error = LookupError("original failure")


def fail(*args):
  raise error


for producer, consumer in [(fail, lambda *_: True), (client.prepare, fail)]:
  try:
    client.visit(model, batches(producer), consumer)
  except LookupError as caught:
    assert caught is error
  else:
    raise AssertionError("expected an unchanged loader or consumer exception")

try:
  client.visit(model, batches(client.prepare), lambda *_: 1)
except TypeError as caught:
  assert "bool" in str(caught)
else:
  raise AssertionError("expected an exact bool continuation flag")
