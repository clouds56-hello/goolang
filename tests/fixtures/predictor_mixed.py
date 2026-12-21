"""Use the documented loader with a Python reference for each optimizer step."""

from copy import deepcopy
from torch.nn.functional import cross_entropy

torch.set_num_threads(1)
samples = [
  ("train.txt", [0, 7, 4]),
  ("train.txt", [8, 9]),
  ("predict.txt", [1, 0]),
  ("predict.txt", [6, 0, 5, 0]),
  ("train.txt", [5, 4, 0]),
]


def compare(dtype, kind):
  torch.manual_seed(42)
  model = client.make_predictor().to(dtype=dtype)
  reference = deepcopy(model)
  optimizers = [torch.optim.AdamW(net.parameters(), lr=0.001) for net in (model, reference)]
  prepared = []
  received = 0
  events = []

  def collate(group):
    batch = prepare(group)
    prepared.append(batch)
    return batch

  def check_inputs(layer, args, kwargs):
    assert layer is model and not args
    assert list(kwargs) == ["input_ids", "attention_mask"]
    for key in kwargs:
      assert kwargs[key] is prepared[received][key]
    events.append("before")

  def scale(layer, args, result):
    events.append("after")
    return {"logits": result["logits"] * 0.5}

  def receive(source, labels, logits):
    nonlocal received
    events.append("receive")
    batch = prepared[received]
    received += 1
    assert source == batch["source"]
    assert client.labels(batch) is labels is batch.get("labels")
    hidden, _ = reference.recurrent(reference.embedding(batch["input_ids"]))
    expected = reference.output(hidden) * 0.5
    assert torch.equal(expected, logits)
    if labels is None:
      assert source == "predict.txt"
      return True
    assert source == "train.txt"
    mask = batch["attention_mask"]
    assert torch.equal(labels[mask], batch["input_ids"][mask])
    assert (labels[~mask] == -100).all()
    for scores, optimizer in zip([logits, expected], optimizers, strict=True):
      optimizer.zero_grad(set_to_none=True)
      loss = cross_entropy(scores[:, :-1].flatten(0, 1), labels[:, 1:].flatten())
      loss.backward()
      optimizer.step()
    for a, b in zip(model.parameters(), reference.parameters(), strict=True):
      assert torch.equal(a.grad, b.grad) and torch.equal(a, b)
    return True

  loader = DataLoader(samples, batch_size=2, collate_fn=collate)
  before = model.register_forward_pre_hook(check_inputs, with_kwargs=True)
  after = model.register_forward_hook(scale)
  try:
    if kind == "cursor":
      batch, value, rest = client.first_mixed(loader, "labels")
      assert len(prepared) == 1 and batch is prepared[0] and value is batch["labels"]
      assert client.visit_mixed(model, [batch], receive) == 1
      assert len(prepared) == received == 1
      assert client.visit_mixed(model, rest, receive) == 2
      assert client.first_mixed(rest, "labels") is None
    elif kind == "generator":
      stream = (batch for batch in loader)

      def once(*args):
        receive(*args)
        return False

      assert client.visit_mixed(model, stream, once) == 1
      assert len(prepared) == received == 1
      assert client.visit_mixed(model, stream, receive) == 2
      assert client.visit_mixed(model, stream, receive) == 0
    else:
      batches = list(loader) if kind == "list" else loader
      assert client.visit_mixed(model, batches, receive) == 3
    assert received == 3
    assert events == ["before", "after", "receive"] * 3
    assert [len(b["input_ids"]) for b in prepared] == [2, 2, 1]
    assert ["labels" in b for b in prepared] == [True, False, True]
    events.clear()
    prepared.clear()
    received = 0
    assert client.visit_mixed(model, loader, lambda *_: False) == 1
    assert len(prepared) == 1 and events == ["before", "after"]
  finally:
    before.remove()
    after.remove()
  return model.state_dict()


for dtype in [torch.float32, torch.float64]:
  state = compare(dtype, "loader")
  for kind in ["cursor", "generator", "list"]:
    other = compare(dtype, kind)
    assert state.keys() == other.keys()
    for name in state:
      assert torch.equal(state[name], other[name]), (dtype, kind, name)

model = client.make_predictor()
events = []
handle = model.register_forward_pre_hook(lambda *_: events.append("called"))
try:
  valid = prepare(samples[:2])
  untouched = iter([valid])
  try:
    client.visit_mixed(model, untouched, report=None)
  except TypeError as error:
    assert "callable" in str(error)
    assert next(untouched) is valid and not events
  else:
    raise AssertionError("accepted a missing reporter")
  assert client.first_mixed([], "labels") is None
  for batch, error in [(False, TypeError), ({}, KeyError), ({**valid, "labels": False}, TypeError)]:
    cursor = iter([batch, valid])
    try:
      client.first_mixed(cursor, "labels")
    except error:
      assert next(cursor) is valid
    else:
      raise AssertionError("expected a bad first batch")
  assert client.labels({"labels": None}) is None
  for key, value, error in [
    ("labels", None, TypeError),
    ("labels", "wrong", TypeError),
    ("source", 12, TypeError),
    ("source", None, KeyError),
    ("attention_mask", True, TypeError),
  ]:
    batch = {**valid, key: value}
    if error is KeyError:
      del batch[key]
    bad = DataLoader([batch], batch_size=1, collate_fn=lambda group: group[0])
    try:
      client.visit_mixed(model, bad, lambda *_: True)
    except error as caught:
      assert key in str(caught), caught
    else:
      raise AssertionError(("unexpected field", key))
    assert not events
  failure = RuntimeError("report interrupted")

  def interrupted(source, labels, logits):
    assert source == valid["source"] and labels is valid["labels"]
    raise failure

  for reporter, expected in [(interrupted, RuntimeError), (lambda *_: 1, TypeError)]:
    stream = iter([valid, valid])
    events.clear()
    try:
      client.visit_mixed(model, stream, report=reporter)
    except expected as error:
      if expected is RuntimeError:
        assert error is failure
      else:
        assert "bool" in str(error)
    else:
      raise AssertionError("expected reporter failure")
    assert events == ["called"] and next(stream) is valid
    assert next(stream, None) is None
finally:
  handle.remove()
