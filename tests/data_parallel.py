"""Compare two real CPU Gloo workers with independent full and split batch updates."""

from copy import deepcopy
from datetime import timedelta
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory


def launch():
  env = {**os.environ, "GLOO_SOCKET_IFNAME": "lo", "OMP_NUM_THREADS": "1",
    "MKL_NUM_THREADS": "1", "OPENBLAS_NUM_THREADS": "1", "CUDA_VISIBLE_DEVICES": ""}
  with TemporaryDirectory(prefix="goo-parallel-") as work:
    store = (Path(work) / "group").as_uri()
    env["GOO_TEST_PARALLEL_DIR"] = work
    workers = []
    try:
      for rank in range(2):
        command = [sys.executable, "-I", __file__, "--rank", str(rank), store, *sys.argv[1:]]
        workers.append(subprocess.Popen(command, env=env))
      status = [p.wait(timeout=150) for p in workers]
      assert status == [0, 0], status
    finally:
      for p in workers:
        if p.poll() is None:
          p.terminate()
          p.wait(timeout=15)


if sys.argv[1] != "--rank":
  launch()
  sys.exit()

import torch
from torch import distributed as dist
from torch.nn import functional

rank = int(sys.argv[2])
store = sys.argv[3]
installed = sys.argv[4] == "--installed"
extensions = not installed and len(sys.argv) > 5
if installed:
  import byte_lm as api
  assert Path(api.__file__).is_relative_to(sys.prefix)
sys.path.insert(0, str(Path(__file__).resolve().parent))
from transformer_reference import causal_scores, exact, predict, reference

if not installed:
  from kernels import load
  module = Path(sys.argv[4]).resolve()
  root = module.parent
  api = load("byte_lm", root / "ext/byte_lm.so" if extensions and rank else module)
  if extensions:
    ops = load("train_ops", root / "train_ops.so")
    sys.modules["train_ops"] = ops

assert not torch.cuda.is_available()
torch.set_num_threads(1)


def reject(call, expected):
  try:
    call()
  except ValueError as error:
    assert expected in str(error), error
    return
  raise AssertionError(f"expected {expected}")


def rows(step):
  # Rank 0 takes three long examples, rank 1 takes two shorter ones.
  ids = torch.randint(47, (5, 12), generator=torch.Generator().manual_seed(100 + step))
  x, y = ids[:, :-1], ids[:, 1:].clone()
  y[:3, :2] = -100
  y[2, 5:] = -100
  y[3:, 6:] = -100
  y[3, :4] = -100
  if step == 1:
    y[3:] = -100
  if step == 2:
    y[:3] = -100
  return x, y, [(x[:3], y[:3]), (x[3:, :6], y[3:, :6])]


def gradients(model):
  return [p.grad.clone() for p in model.parameters()]


def compare(kernel, sdpa, bf16):
  config = dict(vocab_size=47, context=11, width=24, heads=3, layers=2,
    ff_width=37, tie_embeddings=sdpa)
  torch.manual_seed(529 + rank)
  model = api.create_kernel_transformer("cpu", ops, config) if kernel else api.create_transformer(options=config)
  initial = model["tokens"].weight.clone()
  if sdpa:
    api.set_attention(model, "sdpa")
  api.set_activation_checkpointing(model, sdpa)
  api.set_micro_batch_size(model, 2 if rank == 0 else 0)
  api.set_max_grad_norm(model, 0.15)
  if bf16:
    api.set_loss_layout(model, "flat")
  replica = api.data_parallel(model)
  assert replica.module.model is model
  assert torch.equal(initial, model["tokens"].weight) == (rank == 0)
  assert (model["tokens"].weight is model["head"].weight) == sdpa
  torch.manual_seed(529)
  control = reference(**config, kernel=kernel)
  exact(model.state_dict(), control.state_dict())
  optimizer = torch.optim.AdamW(replica.parameters(), lr=0.003)
  expected = torch.optim.AdamW(control.parameters(), lr=0.003)
  score = causal_scores if sdpa else predict

  for step in range(3):
    x, y, groups = rows(step)
    count = y.ne(-100).sum()
    # Compare a single full, padded batch separately from the exact
    # reduction order. Padding is to the right of every scored label.
    control.zero_grad(set_to_none=True)
    with torch.autocast("cpu", dtype=torch.bfloat16, enabled=bf16):
      full = functional.cross_entropy(score(control, x, kernel).transpose(1, 2), y)
    full.backward()
    whole = gradients(control)

    partial = []
    total = []
    for a, b in groups:
      control.zero_grad(set_to_none=True)
      subtotal = 0.
      for start in range(0, a.size(0), 2):
        with torch.autocast("cpu", dtype=torch.bfloat16, enabled=bf16):
          logits = score(control, a[start:start + 2], kernel)
          labels = b[start:start + 2]
          loss = functional.cross_entropy(logits.flatten(0, 1), labels.flatten(), reduction="sum") if bf16 else (
            functional.cross_entropy(logits.transpose(1, 2), labels, reduction="sum"))
        (loss * 2 / count).backward()
        subtotal = subtotal + loss.detach()
      total.append(subtotal)
      partial.append(gradients(control))
    for p, d0, d1, combined in zip(control.parameters(), *partial, whole, strict=True):
      p.grad = (d0 + d1) / 2
      if not bf16:
        torch.testing.assert_close(p.grad, combined, rtol=3e-5, atol=3e-6)
    norm = torch.nn.utils.clip_grad_norm_(control.parameters(), 0.15, error_if_nonfinite=True)
    expected.step()
    a, b = groups[rank]
    loss = api.train_parallel_adamw(replica, optimizer, a, b, bf16=bf16)
    assert loss.ndim == 0 and not loss.requires_grad and loss.device.type == "cpu"
    exact(loss, sum(total) / count)
    torch.testing.assert_close(loss, full.detach(), rtol=0.005 if bf16 else 2e-6, atol=1e-6)
    exact(api.last_grad_norm(model), norm)
    exact(gradients(model), gradients(control))
    exact(model.state_dict(), control.state_dict())
    exact(optimizer.state_dict(), expected.state_dict())
    assert all(entry["step"].item() == step + 1 for entry in optimizer.state.values())
  if not kernel and not bf16:
    invalid_batches(replica, optimizer)
  print(rank, api.__file__, "kernel", kernel, "sdpa", sdpa, "bf16", bf16,
    "loss, gradients, clipping, optimizer and all parameters matched", flush=True)


def invalid_batches(replica, optimizer):
  model = replica.module.model
  before = deepcopy((model.state_dict(), optimizer.state_dict(), gradients(model)))
  x, y = rows(0)[2][rank]
  for a, b in [
    (x.float(), y), (x, y.int()), (x[:, :-1], y), (x[:0], y[:0]), (x[:, :0], y[:, :0]),
    (x.to_sparse(), y), (x, y.to("meta")), (x, None), (x[0], y[0]), (x, torch.full_like(y, -101)),
    (x + 47, y), (x - 47, y), (x, torch.full_like(y, 47)), (x.repeat(1, 2), y.repeat(1, 2)),
  ]:
    if not rank:
      a, b = rows(0)[2][rank]
    reject(lambda: api.train_parallel_adamw(replica, optimizer, a, b), "valid nonempty")
  x, y = rows(0)[2][rank]
  reject(lambda: api.train_parallel_adamw(replica, optimizer, x, torch.full_like(y, -100)),
    "at least one scored label")
  reject(lambda: api.train_parallel_adamw(replica, optimizer, x, y, bf16=bool(rank)), "matching training")
  api.set_max_grad_norm(model, 0.1 if rank else 0.15)
  reject(lambda: api.train_parallel_adamw(replica, optimizer, x, y), "matching training")
  api.set_max_grad_norm(model, 0.15)
  with torch.set_grad_enabled(not rank):
    reject(lambda: api.train_parallel_adamw(replica, optimizer, x, y), "matching training")
  exact((model.state_dict(), optimizer.state_dict(), gradients(model)), before)
  assert api.train_parallel_adamw(replica, optimizer, x, y).isfinite()


assert not dist.is_initialized()
reject(lambda: api.data_parallel(api.create_model()), "initialized")
dist.init_process_group("gloo", init_method=store, rank=rank, world_size=2,
  timeout=timedelta(seconds=45))
try:
  # Same weight shapes with different head counts must fail on all ranks.
  bad = api.create_transformer(options={"heads": 2 if rank else 4})
  reject(lambda: api.data_parallel(bad), "matching trainable")
  for change in [
    lambda model: model.half(),
    lambda model: model.requires_grad_(False),
    lambda model: api.set_attention(model, "sdpa"),
  ]:
    bad = api.create_model()
    if rank:
      change(bad)
    reject(lambda: api.data_parallel(bad), "matching trainable")
  compare(False, False, False)
  compare(False, True, True)
  if extensions:
    compare(True, True, False)
  from parallel_restart import restart
  other = load("byte_lm", module if rank else root / "ext/byte_lm.so") if extensions else api
  restart(api, other, Path(os.environ["GOO_TEST_PARALLEL_DIR"]), ops if extensions else None)
finally:
  dist.destroy_process_group()
assert not dist.is_initialized()
reject(lambda: api.data_parallel(api.create_model()), "initialized")
