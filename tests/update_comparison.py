"""Compare clipped SGD updates in fresh processes. See scripts/benchmark_updates.ts."""

from contextlib import nullcontext
import json
import os
from pathlib import Path
import resource
import sys
import time

import torch


folder, case, variant, size, steps = sys.argv[1:]
size, steps = int(size), int(steps)
sys.path.insert(0, folder)
import byte_lm
import train_ops

device = torch.device(os.environ.get("GOO_DEVICE", "cpu"))
bf16 = os.environ.get("GOO_PRECISION") == "bf16"
if device.type == "cuda" and device.index is not None:
  torch.cuda.set_device(device)
torch.set_num_threads(1)
torch.manual_seed(149)
rate = 0.125


def update_weight(w, gradient):
  if variant == "goo_copy":
    return w.copy_(train_ops.clipped_step(w, gradient, rate))
  if variant == "goo_out":
    return train_ops.clipped_step(w, gradient, rate, out=w)
  if variant == "torch_copy":
    return w.copy_(w - gradient.clamp(-1, 1) * rate)
  assert variant == "torch_add"
  return w.add_(gradient.clamp(-1, 1), alpha=-rate)


def step():
  if variant == "goo_copy":
    return byte_lm.train_clipped_sgd(model, train_ops, x, y, rate, bf16)
  if variant == "goo_out":
    return byte_lm.train_clipped_fused(model, train_ops, x, y, rate, bf16)
  model.zero_grad(set_to_none=True)
  with torch.autocast(device.type, dtype=torch.bfloat16) if bf16 else nullcontext():
    loss = byte_lm.loss_for(model, x, y)
  loss.backward()
  for p in model.parameters():
    update_weight(p.detach(), p.grad)
  return loss.detach()


if case == "weights":
  weight = torch.randn(size, device=device)
  grad = torch.randn_like(weight)
  run = lambda: update_weight(weight, grad)
else:
  assert case == "step"
  model = byte_lm.create_token_model(str(device), size)
  byte_lm.set_loss_layout(model, "flat")
  x = torch.randint(size, (16, 16), device=device)
  y = torch.randint(size, (16, 16), device=device)
  run = step

for _ in range(3):
  run()
if device.type == "cuda":
  torch.cuda.synchronize()
  torch.cuda.reset_peak_memory_stats()
start = time.perf_counter()
for _ in range(steps):
  result = run()
if device.type == "cuda":
  torch.cuda.synchronize()
seconds = time.perf_counter() - start
# Linux reports the high-water mark in KiB. Capture it before loading
# the control result, which would keep a second model in this process.
rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024
gpu = torch.cuda.max_memory_allocated() / 2**20 if device.type == "cuda" else 0

if case == "weights":
  assert result is weight
  state = {"weight": weight.cpu()}
else:
  state = {k: v.cpu() for k, v in model.state_dict().items()}
  state["loss"] = result.cpu()
assert all(torch.isfinite(t).all() for t in state.values())
reference = Path(folder) / "reference.pt"
if not reference.exists():
  assert variant == "torch_copy"
  torch.save(state, reference)
else:
  control = torch.load(reference, weights_only=True, map_location="cpu")
  if device.type == "cpu":
    torch.testing.assert_close(state, control, rtol=0, atol=0)
  else:
    torch.testing.assert_close(state, control)
print(json.dumps({
  "variant": variant, "seconds": seconds, "rss": rss, "gpu": gpu,
  "torch": torch.__version__, "device": torch.cuda.get_device_name() if gpu else "cpu",
  "values": len(state),
}))
