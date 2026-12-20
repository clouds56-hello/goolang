"""A pair of CPU Gloo workers and a single-process training reference."""

from copy import deepcopy
from datetime import timedelta
from functools import partial
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from unittest.mock import patch


def launch():
  env = {**os.environ, "GLOO_SOCKET_IFNAME": "lo", "OMP_NUM_THREADS": "1",
    "MKL_NUM_THREADS": "1", "OPENBLAS_NUM_THREADS": "1", "CUDA_VISIBLE_DEVICES": ""}
  with TemporaryDirectory(prefix="goo-epoch-") as work:
    processes = []
    try:
      for rank in range(2):
        cmd = [sys.executable, "-I", "-u", __file__, "--rank", str(rank), work,
          sys.argv[min(1 + rank, len(sys.argv) - 1)]]
        processes.append(subprocess.Popen(cmd, env=env))
      statuses = [p.wait(timeout=135) for p in processes]
      assert statuses == [0, 0], statuses
    finally:
      for process in processes:
        if process.poll() is None:
          process.terminate()
          process.wait(timeout=10)


if sys.argv[1] != "--rank":
  launch()
  sys.exit()

import torch
from torch import distributed as dist, nn
from torch.nn import functional

rank = int(sys.argv[2])
work = Path(sys.argv[3])
root = sys.argv[4]
if root != "installed":
  sys.path.insert(0, str(Path(root).resolve()))
import causal_epoch as api
import rotary_lm

if root == "installed":
  for package in [api, rotary_lm]:
    assert Path(package.__file__).is_relative_to(sys.prefix)
torch.set_num_threads(1)
torch.use_deterministic_algorithms(True)


def group(store):
  return dict(init_method=(work / store).as_uri(), rank=rank, world_size=2,
    timeout=timedelta(seconds=35))


def guide():
  path = Path(__file__).resolve().parents[1] / "rfcs/0240-parallel-causal-epoch.md"
  source = path.read_text(encoding="utf-8").split("```python\n")[1].split("```")[0]
  # Keep the guide intact and replace torchrun's rendezvous with a local file.
  init = partial(dist.init_process_group, **group("guide"))
  with patch.object(dist, "init_process_group", init):
    scope = {}
    exec(compile(source, str(path), "exec"), scope)
    print(rank, api.__file__, scope["result"])


sys.path.insert(0, str(Path(__file__).resolve().parent))
from rotary_reference import Reference
from parallel_epoch_errors import conditional, failures, pair, preflight, reject
sys.path.pop(0)


def shards(empty):
  rng = torch.Generator().manual_seed(448)
  data = [[], []]
  for worker, count in enumerate([5, 0 if empty else 3]):
    for i in range(count):
      shape = (1 + (i + worker) % 3, 5 + i + 2 * worker)
      ids = torch.randint(0, 29, shape, generator=rng)
      labels = torch.randint(0, 29, shape, generator=rng)
      mask = torch.ones_like(ids, dtype=torch.bool)
      mask[:, 0] = False
      mask[0, -1] = False
      mask[-1, 2] = False
      labels[0, 1] = -100
      if worker and i < 2:
        # No scores at all on one worker in the first accumulation group.
        labels.fill_(-100)
        if i == 1:
          mask.zero_()
      if not worker:
        mask[0, :3] = True
        labels[0, 1] = 5
      data[worker].append(dict(input_ids=ids, labels=labels, attention_mask=mask))
  return data


class Once:
  """Detect replay and reading beyond the end of a finite stream."""
  def __init__(self, rows):
    self.rows = iter(rows)
    self.taken = 0
    self.done = False

  def __iter__(self):
    return self

  def __next__(self):
    assert not self.done
    try:
      item = next(self.rows)
    except StopIteration:
      self.done = True
      raise
    self.taken += 1
    return item


def optimizer_for(model):
  params = list(model.parameters())
  opt = torch.optim.AdamW([{"params": params[1:]}, {"params": params[:1], "lr": 0.003}],
    lr=0.002, eps=1e-5, weight_decay=0.05, foreach=False)
  return opt, torch.optim.lr_scheduler.StepLR(opt, step_size=1, gamma=0.92)


def snapshot(model, optimizer, schedule, report):
  grad = {name: p.grad for name, p in model.named_parameters()}
  return deepcopy((report, grad, model.state_dict(), optimizer.state_dict(), schedule.state_dict()))


def report(records, updates):
  rows, tokens, correct, total = map(sum, zip(*records))
  return dict(batches=len(records), rows=rows, tokens=tokens, correct=correct,
    loss=total / tokens, accuracy=correct / tokens, updates=updates)


def reference(model, data, accumulate, limit):
  # One independent model, removing padding row by row. Differentiate
  # the global mean once, without any Goo training or collective calls.
  optimizer, schedule = optimizer_for(model)
  history, epoch = [], []
  for start in range(0, max(map(len, data)), accumulate):
    optimizer.zero_grad(set_to_none=True)
    losses = []
    records = []
    for shard in data:
      for row in shard[start:start + accumulate]:
        mask = row["attention_mask"]
        targets = row["labels"][:, 1:].clone()
        targets[~(mask[:, :-1] & mask[:, 1:])] = -100
        logits = model(row["input_ids"], mask)[:, :-1]
        scores = logits[targets != -100]
        labels = targets[targets != -100]
        loss = functional.cross_entropy(scores, labels, reduction="sum")
        records.append((len(targets), len(labels), int((scores.argmax(-1) == labels).sum()), loss.item()))
        losses.append(loss)
    summary = report(records, len(history) + 1)
    (sum(losses) / summary["tokens"]).backward()
    if limit:
      assert nn.utils.clip_grad_norm_(model.parameters(), limit) > limit
    optimizer.step()
    schedule.step()
    history.append(snapshot(model, optimizer, schedule, summary))
    epoch.extend(records)
  return history, report(epoch, len(history))


def same_workers(tensors):
  flat = torch.cat([t.detach().flatten().double() for t in tensors])
  copy = flat.clone()
  dist.broadcast(copy, src=0)
  assert torch.equal(copy, flat)


def compare(dtype, chunk=0, tied=False, empty=False, selected=False):
  data = shards(empty)
  prior = deepcopy(data)
  limit = 0.09 if chunk else 0.0
  accumulate = 2
  options = dict(vocab_size=29, width=24, heads=4, layers=2, ff_width=37,
    kv_heads=2, max_length=32, tie_embeddings=tied, compact_attention=bool(chunk))
  torch.manual_seed(701)
  initial = rotary_lm.make_decoder(**options).to(dtype)
  oracle = Reference(**options).to(dtype)
  oracle.load_state_dict(initial.state_dict())
  torch.manual_seed(701 + rank)
  net = rotary_lm.make_decoder(**options, checkpoint_blocks=tied).to(dtype)
  rotary_lm.move_decoder(net, "cpu")
  if rank:
    assert not torch.equal(net.tokens.weight, initial.tokens.weight)
  if tied:
    net.blocks[0].k_proj.requires_grad_(False)
    oracle.blocks[0].k_proj.requires_grad_(False)
  expected, epoch = reference(oracle, data, accumulate, limit)
  optimizer, schedule = optimizer_for(net)
  history = []
  stream = Once(data[rank])

  def record(row):
    assert stream.taken == min(len(data[rank]), accumulate * row["updates"])
    history.append(snapshot(net, optimizer, schedule, row))

  result = api.train_parallel_epoch(net, optimizer, stream, accumulate=accumulate, max_grad_norm=limit,
    scheduler=schedule, on_update=record, loss_chunk_size=chunk, project_targets_only=selected)
  assert stream.done and all(p.grad is None for p in net.parameters())
  assert len(history) == len(expected) == 3
  tolerance = 1e-11 if dtype == torch.float64 else 3e-6
  torch.testing.assert_close(data, prior, rtol=0, atol=0)
  torch.testing.assert_close(result, epoch, rtol=tolerance, atol=tolerance)
  worst = 0.0
  for actual, wanted in zip(history, expected, strict=True):
    torch.testing.assert_close(actual, wanted, rtol=tolerance, atol=tolerance)
    for name, grad in actual[1].items():
      if grad is not None:
        worst = max(worst, float((grad - wanted[1][name]).abs().max()))
    same_workers(actual[2].values())
    same_workers(value for state in actual[3]["state"].values() for value in state.values())
  if not rank:
    print(dtype, "chunk", chunk, "tied", tied, "selected", selected, [state[0]["tokens"] for state in history],
      "targets per group, max gradient difference", worst)


net, opt = pair()
reject(lambda: api.train_parallel_epoch(net, opt, []), ValueError, "initialized")
guide()
dist.init_process_group("gloo", **group("main"))
try:
  preflight(api, rank)
  conditional(api, rank)
  failures(api, rank)
  compare(torch.float64)
  compare(torch.float64, chunk=3, tied=True)
  compare(torch.float32, chunk=7)
  compare(torch.float32, empty=True)
  compare(torch.float64, chunk=3, tied=True, selected=True)
  compare(torch.float32, chunk=7, empty=True, selected=True)
finally:
  dist.destroy_process_group()
print(rank, "parallel checks passed", api.__file__)
