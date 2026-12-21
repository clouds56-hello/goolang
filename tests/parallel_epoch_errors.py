"""Exercise coordinated exits and conditional parameter use on two real ranks."""

from contextlib import nullcontext
from copy import deepcopy
from unittest.mock import patch

import torch
import rotary_lm
from torch import distributed as dist, nn
from torch.nn import functional


class Select(nn.Module):
  def __init__(self, sparse=False):
    super().__init__()
    self.unused = nn.Parameter(torch.randn(17, 17))
    self.tables = nn.ModuleList(nn.Embedding(17, 17, sparse=sparse) for _ in range(2))

  def forward(self, input_ids, choice=0):
    return {"logits": self.tables[choice](input_ids)}


def batch(choice=0):
  return dict(input_ids=torch.tensor([[2, 8, 7, 11], [4, 9, 9, 10]]), choice=choice)


def pair(sparse=False):
  torch.manual_seed(88)
  model = Select(sparse)
  return model, torch.optim.AdamW(model.parameters(), lr=0.005, weight_decay=0.3, foreach=False)


def conditional(api, rank):
  net, opt = pair()
  previous = deepcopy(net.state_dict())
  expected, ref = pair()
  history = []
  for choices in [(0, 1), (0, 0), (1, 1)]:
    ref.zero_grad(set_to_none=True)
    tokens = 0
    for choice in choices:
      row = batch(choice)
      scores = expected(**row)["logits"][:, :-1]
      labels = row["input_ids"][:, 1:].flatten()
      functional.cross_entropy(scores.flatten(0, 1), labels, reduction="sum").backward()
      tokens += labels.numel()
    for param in expected.parameters():
      if param.grad is not None:
        param.grad.div_(tokens)
    ref.step()
    history.append(deepcopy(([p.grad for p in expected.parameters()], ref.state_dict())))

  # Replace a gradient with a noncontiguous view on just one rank.
  # The reduction must use the newly attached contiguous tensor.
  replaced = []

  def transpose_twice(p):
    p.grad = p.grad.t().contiguous().t()
    assert not p.grad.is_contiguous()
    replaced.append(p.grad)

  if rank == 0:
    net.tables[0].weight.register_post_accumulate_grad_hook(transpose_twice)

  def check(update):
    actual = ([p.grad for p in net.parameters()], opt.state_dict())
    assert all(g is None or g.is_contiguous() for g in actual[0])
    torch.testing.assert_close(actual, history[update["updates"] - 1], atol=0, rtol=0)

  rows = [batch(rank), batch(0), batch(1)]
  result = api.train_parallel_epoch(net, opt, rows, on_update=check)
  assert len(replaced) == (2 if rank == 0 else 0)
  assert result["tokens"] == 36 and result["updates"] == 3
  assert torch.equal(net.unused, previous["unused"]) and net.unused not in opt.state
  torch.testing.assert_close(net.state_dict(), expected.state_dict(), atol=0, rtol=0)
  assert all(p.grad is None for p in net.parameters())


def reject(fn, kind, message, original=None):
  try:
    fn()
  except kind as error:
    assert message in str(error), (message, error)
    if original is not None:
      assert error is original
    return
  raise AssertionError(f"expected {kind} containing {message}")


def preflight(api, rank):
  net, opt = pair()
  train = api.train_parallel_epoch
  # Agreement has to precede broadcast even when shapes happen to match.
  with torch.no_grad():
    net.unused.add_(rank)
  previous = deepcopy(net.state_dict())
  for opts in [dict(accumulate=1 + rank), dict(max_grad_norm=rank * 0.1),
      dict(on_update=print if rank else None)]:
    reject(lambda: train(net, opt, [batch()], **opts), ValueError, "matching")
  # The reporter check belongs inside the rank-local setup outcome.
  # Neither worker may reset the optimizer, read a row or receive a broadcast.
  row = batch()
  rows = iter([row])
  with patch.object(opt, "zero_grad") as reset:
    reject(lambda: train(net, opt, rows, on_update=False if rank else print),
      ValueError if rank else RuntimeError, "on_update must be callable" if rank else "setup")
    reset.assert_not_called()
  assert next(rows) is row and not opt.state
  torch.testing.assert_close(net.state_dict(), previous, atol=0, rtol=0)
  failure = LookupError("reading model parameters")
  rows = iter([row])
  with patch.object(net, "parameters", side_effect=failure) if rank else nullcontext():
    reject(lambda: train(net, opt, rows, on_update=print),
      LookupError if rank else RuntimeError, "reading model" if rank else "setup",
      original=failure if rank else None)
  assert next(rows) is row and not opt.state
  torch.testing.assert_close(net.state_dict(), previous, atol=0, rtol=0)
  # Only the second worker has a bad parameter. Both checks must
  # finish in coordinated setup before reading or broadcasting.
  for method in ["parameters", "named_parameters"]:
    overrides = {"parameters": lambda: iter([object()])}
    if method == "named_parameters":
      valid = list(net.parameters())
      overrides = {
        "parameters": lambda: iter(valid),
        "named_parameters": lambda: iter([("bad", object())]),
      }
    with patch.multiple(net, **overrides) if rank else nullcontext():
      row = batch()
      rows = iter([row])
      reject(lambda: train(net, opt, rows), TypeError if rank else RuntimeError,
        "ModelParameter" if rank else "setup")
      assert next(rows) is row and not opt.state
    torch.testing.assert_close(net.state_dict(), previous, atol=0, rtol=0)
  # A bad optimizer entry on one worker must stop both before broadcast.
  if rank:
    opt.param_groups[0]["params"].append(object())
  row = batch()
  rows = iter([row])
  reject(lambda: train(net, opt, rows), ValueError if rank else RuntimeError,
    "distinct optimizer parameters" if rank else "setup")
  assert next(rows) is row and not opt.state
  torch.testing.assert_close(net.state_dict(), previous, atol=0, rtol=0)
  if rank:
    opt.param_groups[0]["params"].pop()
    opt.param_groups[0]["params"].reverse()
  reject(lambda: train(net, opt, [batch()]), ValueError, "matching")
  if rank:
    opt.param_groups[0]["params"].reverse()
    opt.param_groups[0]["lr"] *= 2
  reject(lambda: train(net, opt, [batch()]), ValueError, "matching")
  torch.testing.assert_close(net.state_dict(), previous, atol=0, rtol=0)
  for change in [nn.Module.half, nn.Module.eval, nn.Module.double]:
    net, opt = pair()
    if rank:
      change(net)
    if change is nn.Module.double:
      reject(lambda: train(net, opt, [batch()]), ValueError, "matching")
    else:
      reject(lambda: train(net, opt, [batch()]), ValueError if rank else RuntimeError,
        "expected" if rank else "setup")
  net, opt = pair()
  for mode in [torch.no_grad(), torch.inference_mode(), torch.autocast("cpu")]:
    with mode if rank else nullcontext():
      reject(lambda: train(net, opt, [batch()]), ValueError if rank else RuntimeError,
        "" if rank else "setup")
  same = rotary_lm.make_decoder(17, width=16, heads=2)
  head_opt = torch.optim.AdamW(same.parameters())
  reject(lambda: train(same, head_opt, [], loss_chunk_size=2, project_targets_only=bool(rank)),
    ValueError, "matching")
  reject(lambda: train(same, head_opt, [], project_targets_only=bool(rank)),
    ValueError if rank else RuntimeError, "loss_chunk_size" if rank else "setup")
  # A head-count change need not change any projection shape.
  different = rotary_lm.make_decoder(17, width=16, heads=2 if rank else 4)
  adam = torch.optim.AdamW(different.parameters())
  reject(lambda: train(different, adam, [batch()]), ValueError, "matching")
  wrapped = nn.parallel.DistributedDataParallel(net)
  reject(lambda: train(wrapped, opt, [batch()]), ValueError, "plain model")
  reject(lambda: train(net, opt, []), ValueError, "scored target")
  ignored = dict(batch(), labels=torch.full((2, 4), -100))
  reject(lambda: train(net, opt, [ignored]), ValueError, "scored target")
  assert not opt.state and all(p.grad is None for p in net.parameters())


def failures(api, rank):
  bomb = OSError("rank failure")

  def fail(*args, **kwargs):
    if rank:
      raise bomb

  def interrupt():
    yield batch()
    fail()
    yield batch()

  class Broken:
    def __iter__(self):
      fail()
      return iter([batch()])

  def check(net, opt, rows, phase, kind=OSError, text="rank failure", **options):
    reject(lambda: api.train_parallel_epoch(net, opt, rows, **options),
      kind if rank else RuntimeError, text if rank else phase,
      original=bomb if rank and kind is OSError else None)
    assert all(p.grad is None for p in net.parameters())
    # Peers can still agree on the next collective.
    dist.barrier()

  net, opt = pair()
  check(net, opt, Broken(), "loader setup")
  check(net, opt, interrupt(), "batch processing", accumulate=2)
  check(net, opt, [batch(), None if rank else batch()], "batch processing",
    ValueError, "batch mapping", accumulate=2)
  with patch.object(net, "forward", side_effect=fail if rank else net.forward):
    check(net, opt, [batch()], "batch processing")
  with patch.object(opt, "zero_grad", side_effect=fail if rank else opt.zero_grad):
    check(net, opt, [batch()], "loader setup")
  assert not opt.state
  if rank:
    net.tables[0].weight.register_hook(fail)
  check(net, opt, [batch()], "batch processing")
  net, opt = pair(sparse=bool(rank))
  check(net, opt, [batch()], "batch processing", ValueError, "dense gradients")
  net, opt = pair()
  if rank:
    net.tables[0].weight.register_hook(lambda g: g * float("nan"))
  reject(lambda: api.train_parallel_epoch(net, opt, [batch()]), RuntimeError, "non-finite")
  assert not opt.state and all(p.grad is None for p in net.parameters())
  net, opt = pair()
  check(net, opt, interrupt(), "batch processing")
  assert all(state["step"] == 1 for state in opt.state.values()) and opt.state
  net, opt = pair()
  check(net, opt, [batch()] * 2, "optimizer update", on_update=fail)
  assert all(state["step"] == 1 for state in opt.state.values()) and opt.state
  net, opt = pair()
  with patch.object(opt, "step", side_effect=fail if rank else opt.step):
    check(net, opt, [batch()] * 2, "optimizer update")
  assert bool(opt.state) == (rank == 0)
  if not rank:
    print("coordinated setup, iterator, model, backward, optimizer and callback failures passed")
