"""Compare worker-local records and every synchronized update with PyTorch."""

from copy import deepcopy
import builtins
import json
import math
import os
from pathlib import Path
from unittest.mock import patch

import torch
from torch import distributed as dist
from torch.nn import functional
from torch.nn.parallel import DistributedDataParallel as DDP

from record_reference import batch, vocab
from transformer_reference import causal_scores, exact, predict, reference


def read(path):
  return torch.load(path, weights_only=True, map_location="cpu")


def publish(path, data):
  if dist.get_rank() == 0:
    path.write_bytes(data)
  dist.barrier()


def records(path, pairs, ending):
  parts = []
  for index, (prompt, completion) in enumerate(pairs):
    row = dict(q=prompt, a=completion, id=index)
    if not index:
      row["extra"] = "z" * 65537
    line = json.dumps(row, ensure_ascii=False).encode()
    if index < len(pairs) - 1:
      line += ending
    parts.append(line)
  publish(path, b"".join(parts))
  return [sum(map(len, parts[:i])) for i in range(len(parts) + 1)]


def rate(step):
  if step == 1:
    return 0.001
  if step >= 5:
    return 0.0001
  return 0.0001 + (0.002 - 0.0001) * ((1 + math.cos(math.pi * ((step - 2) / 3))) / 2)


def expected_steps(control, shards, offsets, kernel, bpe, bf16):
  optimizer = torch.optim.AdamW(control.parameters(), lr=0.002)
  score = causal_scores if bpe else predict
  step = rows = tokens = 0
  for epoch in [1, 2]:
    for start in range(0, max(map(len, shards)), 3):
      step += 1
      groups = [shard[start:start + 3] for shard in shards]
      local = [batch(group, bpe) if group else (torch.tensor([[0]]), torch.tensor([[-100]]))
        for group in groups]
      total = sum(y.ne(-100).sum().item() for _, y in local)
      rows += sum(map(len, groups))
      tokens += total
      optimizer.param_groups[0]["lr"] = rate(step)
      gradients = []
      pieces = []
      for rank, (x, y) in enumerate(local):
        optimizer.zero_grad(set_to_none=True)
        for pos in range(0, x.size(0), 2):
          a, b = x[pos:pos + 2], y[pos:pos + 2]
          with torch.autocast("cpu", enabled=bf16, dtype=torch.bfloat16):
            logits = score(control, a, kernel)
            values, labels = (logits.flatten(0, 1), b.flatten()) if bpe else (logits.transpose(1, 2), b)
            loss = functional.cross_entropy(values, labels, reduction="sum")
          if rank == dist.get_rank():
            pieces.append((a, labels, loss.detach()))
          (loss * 2 / total).backward()
        gradients.append([p.grad.clone() for p in control.parameters()])
      for p, first, second in zip(control.parameters(), *gradients, strict=True):
        p.grad = (first + second) / 2
      torch.nn.utils.clip_grad_norm_(control.parameters(), 0.15, error_if_nonfinite=True)
      optimizer.step()
      lines = [min(len(shard), start + 3) for shard in shards]
      cursors = torch.tensor([[data[line], line] for data, line in zip(offsets, lines, strict=True)])
      state = dict(model=control.state_dict(), optimizer=optimizer.state_dict(), epoch=epoch,
        positions=cursors, step=step, rows=rows, tokens=tokens)
      yield deepcopy((pieces, state))


def run(api, paths, options, **changes):
  base, shards, output = paths
  env = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
  env.update(options, **changes)
  with patch.dict(os.environ, env, clear=True):
    api.fine_tune_parallel(str(base), list(map(str, shards)), str(output))


def compare(api, other, root, ops, bpe, bf16, empty=False):
  kernel = ops is not None
  config = dict(vocab_size=258 if bpe else 256, width=24, heads=3, layers=2,
    ff_width=49, context=15, tie_embeddings=bpe)
  torch.manual_seed(523)
  control = reference(kernel=kernel, **config)
  base, output, state = [root / f"{name}.pt" for name in ["base", "model", "state"]]
  paths = [root / f"rank{i}.jsonl" for i in range(2)]
  if not dist.get_rank():
    model = api.create_kernel_transformer("cpu", ops, config) if kernel else api.create_transformer(options=config)
    model.load_state_dict(control.state_dict())
    if bpe:
      api.set_attention(model, "sdpa")
    api.save_model(model, str(base), vocab=vocab if bpe else b"")
  dist.barrier()
  shards = [
    [("aba", "b"), ("题", "答\n"), (" sky", "blue"), ("😀", "ab"), ("a", "bab"),
      ("abc", "ab"), ("abab", "🦀")],
    [] if empty else [("火", "red"), ("aa", "abab"), ("hello ", "世界"), ("x", "a")],
  ]
  offsets = [records(paths[i], rows, b"\n" if i else b"\r\n") for i, rows in enumerate(shards)]
  options = dict(GOO_EPOCHS="2", GOO_BATCH_SIZE="3", GOO_MICRO_BATCH_SIZE="2",
    GOO_PROMPT_FIELD="q", GOO_COMPLETION_FIELD="a", GOO_MAX_GRAD_NORM="0.15",
    GOO_PRECISION="bf16" if bf16 else "fp32", GOO_LOSS_LAYOUT="flat" if bpe else "sequence",
    GOO_ACTIVATION_CHECKPOINTING="1" if bpe else "0", GOO_LEARNING_RATE="0.002",
    GOO_WARMUP_STEPS="2", GOO_DECAY_END="5", GOO_MIN_LEARNING_RATE="0.0001",
    GOO_SAVE_STATE=str(state), GOO_SAVE_EVERY="1")
  before = [p.read_bytes() for p in [base, *paths]]
  expected = list(expected_steps(control, shards, offsets, kernel, bpe, bf16))
  saved, inputs, losses, starts = [], [], [], []
  write, forward, score, opened = torch.save, DDP.forward, functional.cross_entropy, builtins.open
  rank = dist.get_rank()

  def snapshot(data, *args, **kwargs):
    if data.get("format") == "goo.byte_lm.parallel":
      saved.append(deepcopy(data))
    return write(data, *args, **kwargs)

  def record_inputs(model, value):
    inputs.append(value.clone())
    return forward(model, value)

  def record_loss(scores, labels, **kwargs):
    loss = score(scores, labels, **kwargs)
    # A single microbatch's detached loss can share the storage that
    # Gloo subsequently reduces in place. Snapshot the local value now.
    losses.append((labels.clone(), loss.detach().clone()))
    return loss

  class Reader:
    def __init__(self, stream):
      self.file = stream

    def __enter__(self):
      return self

    def __exit__(self, *args):
      self.file.close()

    def __getattr__(self, name):
      return getattr(self.file, name)

    def readline(self, limit):
      starts.append(self.file.tell())
      return self.file.readline(limit)

  def observe(path, *args, **kwargs):
    file = opened(path, *args, **kwargs)
    if path in list(map(str, paths)):
      assert path == str(paths[rank])
      return Reader(file)
    return file

  args = (base, paths, output)
  with patch.object(torch, "save", snapshot), patch.object(DDP, "forward", record_inputs), \
    patch.object(functional, "cross_entropy", record_loss), patch.object(builtins, "open", observe):
    run(api, args, options, GOO_STEPS="2")
    prefix = read(state)
    assert prefix["step"] == 2
    starts.clear()
    run(other, args, options, GOO_RESUME=str(state), GOO_STEPS="4")
    assert starts[0] == prefix["positions"][rank, 0].item()
    second = read(state)
    assert second["epoch"] == 2 and second["step"] == 4
    starts.clear()
    run(api, args, options, GOO_RESUME=str(state))
    assert starts[0] == second["positions"][rank, 0].item()
  assert len(inputs) == len(losses)
  actual = [(a, b, loss) for a, (b, loss) in zip(inputs, losses, strict=True)]
  exact(actual, [item for chunks, _ in expected for item in chunks])
  assert len(saved) == (0 if rank else len(expected))
  if not rank:
    for current, (_, desired) in zip(saved, expected, strict=True):
      exact({k: current[k] for k in desired}, desired)
  final = read(state)
  exact({k: final[k] for k in expected[-1][1]}, expected[-1][1])
  exported = read(output)
  exact(dict(control.state_dict()), exported["weights"])
  assert exported.get("bpe_vocab", b"") == (vocab if bpe else b"")
  assert before == [p.read_bytes() for p in [base, *paths]]
  dist.barrier()
  print(rank, "ordered restart", kernel, bpe, bf16, empty, "6 independent updates matched", flush=True)
  return args, options


def reject(call, messages):
  try:
    call()
  except ValueError as exc:
    assert any(s in str(exc) for s in messages), (exc, messages)
  else:
    raise AssertionError(f"expected one of {messages}")
  dist.barrier()


def failures(api, paths, options):
  base, shards, output = paths
  state = Path(options["GOO_SAVE_STATE"])
  before = (output.read_bytes(), state.read_bytes())
  resumed = {**options, "GOO_RESUME": str(state)}
  reject(lambda: run(api, (base, shards[:1], output), options), ["one shard"])
  reject(lambda: run(api, (base, shards, base), options), ["distinct"])
  reject(lambda: run(api, (base, [shards[0]] * 2, output), options), ["distinct"])
  reject(lambda: run(api, paths, options, GOO_SAVE_STATE=str(output)), ["distinct"])
  reject(lambda: run(api, paths, options, GOO_SAVE_STATE=""), ["GOO_SAVE_EVERY"])
  reject(lambda: run(api, paths, resumed, GOO_BATCH_SIZE="4"), ["settings or input"])
  reject(lambda: run(api, paths, resumed, GOO_STEPS="1"), ["progress or run limit"])
  reject(lambda: run(api, paths, options, GOO_EPOCHS=str(dist.get_rank() + 1)), ["identical training"])
  reject(lambda: run(api, (base, shards[::-1], output), resumed), ["settings or input"])
  reject(lambda: run(api, paths, options, GOO_RESUME=str(base)), ["distinct"])
  broken = state.with_name("broken.pt")
  publish(broken, base.read_bytes())
  reject(lambda: run(api, paths, options, GOO_RESUME=str(broken)), ["expected a parallel"])

  def invalid_state(mutate, *messages):
    if not dist.get_rank():
      data = read(state)
      mutate(data)
      torch.save(data, broken)
    dist.barrier()
    reject(lambda: run(api, paths, options, GOO_RESUME=str(broken)), messages)
    assert (output.read_bytes(), state.read_bytes()) == before

  def bad_boundary(data):
    # The counts describe one regular update of the second epoch,
    # but both offsets point into the first record's long extra field.
    data.update(positions=torch.tensor([[107, 3], [144, 3]]), step=4, rows=17)

  invalid_state(bad_boundary, "record boundary")
  invalid_state(lambda d: d["positions"][1, 0].sub_(1), "incomplete shard batch")
  invalid_state(lambda d: d.update(rows=d["rows"] + 1), "parallel counters")
  invalid_state(lambda d: d["settings"].update(bf16=1), "settings or input")
  invalid_state(lambda d: d["model"]["head.weight"].fill_(float("nan")), "invalid parallel model")
  invalid_state(lambda d: d["model"].pop("head.weight"), "invalid parallel model")
  invalid_state(lambda d: d["optimizer"]["param_groups"][0].update(lr=1.), "invalid parallel model")
  for key, value in [("exp_avg", math.inf), ("exp_avg_sq", -1.), ("step", 1)]:
    invalid_state(lambda d: d["optimizer"]["state"][0][key].fill_(value), "invalid parallel model")
  publish(broken, b"truncated checkpoint")
  reject(lambda: run(api, paths, options, GOO_RESUME=str(broken)), ["could not read"])
  assert (output.read_bytes(), state.read_bytes()) == before

  def fail_save(data, target):
    Path(target).write_bytes(b"incomplete")
    raise OSError("interrupted state write")

  with patch.object(torch, "save", fail_save):
    reject(lambda: run(api, paths, options), ["could not publish"])
    reject(lambda: run(api, paths, options, GOO_SAVE_STATE="", GOO_SAVE_EVERY="0"), ["could not publish"])
  assert (output.read_bytes(), state.read_bytes()) == before

  # Change a shard without changing its size. The checkpoint must not
  # be accepted just because the prior byte offset still makes sense.
  original = shards[1].read_bytes()
  dist.barrier()
  publish(shards[1], original.replace(b"hello", b"Hallo"))
  reject(lambda: run(api, paths, resumed), ["settings or input"])
  assert (output.read_bytes(), state.read_bytes()) == before

  # Linking an input changes ctime. Exercise alias detection only once
  # the tests that depend on the original metadata have finished.
  alias = state.with_name("alias.pt")
  if not dist.get_rank():
    alias.hardlink_to(shards[0])
  dist.barrier()
  reject(lambda: run(api, (base, shards, alias), options), ["distinct"])
  reject(lambda: run(api, paths, options, GOO_SAVE_STATE=str(alias)), ["distinct"])

  publish(shards[0], b"")
  publish(shards[1], b"")
  reject(lambda: run(api, paths, options), ["at least one record"])
  for row in [b"{", b"\xff", b'{"q":"x","a":""}', b'{"q":"x","a":"this is much too long"}']:
    publish(shards[1], row)
    reject(lambda: run(api, paths, options), ["another worker", "worker 1"])
  assert (output.read_bytes(), state.read_bytes()) == before

  # A later error leaves the first complete step recoverable.
  publish(shards[0], b'{"q":"a","a":"b"}\n' * 4)
  publish(shards[1], b'{"q":"c","a":"d"}\r\n' * 3 + b"{")
  reject(lambda: run(api, paths, options), ["another worker", "worker 1 line 4"])
  assert output.read_bytes() == before[0]
  saved = read(state)
  assert saved["step"] == 1 and saved["tokens"] == saved["rows"] == 6
  assert saved["positions"][:, 1].tolist() == [3, 3]
  dist.barrier()
  print(dist.get_rank(), "invalid settings, data, cursors and interrupted publication passed", flush=True)


def restart(api, other, root, ops):
  compare(api, other, root, None, False, False)
  args, options = compare(api, other, root, None, True, True)
  failures(other, args, options)
  if ops:
    compare(api, other, root, ops, True, False, empty=True)
