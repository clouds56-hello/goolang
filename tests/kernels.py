"""Cross-check compiled Goo kernels and a full training update against PyTorch."""

from contextlib import nullcontext
import copy
import importlib.util
import os
from pathlib import Path
import statistics
import sys
import time

import torch
import torch.nn.functional as functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from byte_lm import check_steps, kernel_control, reference
from kernel_outputs import check_outputs


def load(name, path):
  spec = importlib.util.spec_from_file_location(name, path)
  module = importlib.util.module_from_spec(spec)
  spec.loader.exec_module(module)
  return module


def equal(actual, expected):
  torch.testing.assert_close(actual, expected, rtol=0, atol=0, equal_nan=True)


def rejects(error, fn, *args):
  try:
    fn(*args)
  except error:
    return
  raise AssertionError((error, fn))


def check(ops, device):
  torch.manual_seed(135)
  assert ops.clipped_step(1.0, -2.0, 0.25) == 1.25
  for dtype in [torch.float16, torch.bfloat16, torch.float32, torch.float64]:
    compute = torch.float64 if dtype == torch.float64 else torch.float32
    for shape in [(), (0,), (3, 0), (1,), (3, 5), (257,), (2049, 129)]:
      x = torch.randn(shape, device=device, dtype=dtype)
      g = torch.randn(x.numel() + 1, device=device, dtype=dtype)[1:].view(shape)
      original = x.clone()
      a, b = x.to(compute), g.to(compute)
      out = ops.clipped_step(x, g, 0.125)
      equal(out, (a - b.clamp(-1, 1) * 0.125).to(dtype))
      equal(ops.scaled_add(x, g, 0.125), (a + b * 0.125).to(dtype))
      equal(ops.residual_relu(x, g, -0.5), (a + b - 0.5).relu().to(dtype))
      equal(ops.scaled_add(0.25, x, g), (0.25 + a * b).to(dtype))
      equal(ops.clipped_step(x, -2.0, x), (a + a).to(dtype))
      equal(x, original)
      if x.numel():
        assert out.data_ptr() not in {x.data_ptr(), g.data_ptr()}
    nonfinite = torch.tensor(
      [float("nan"), -float("inf"), float("inf"), -0.0],
      device=device, dtype=dtype,
    )
    equal(ops.clip_gradient(nonfinite), nonfinite.clamp(-1, 1))
    assert torch.signbit(ops.clip_gradient(nonfinite)[-1]).item()
    if dtype in [torch.float16, torch.bfloat16]:
      # Midpoints round to the even neighbor, in both directions.
      step = torch.finfo(dtype).eps
      x = torch.tensor([1.0, 1 + step, -1.0, -1 - step], device=device, dtype=dtype)
      equal(ops.scaled_add(x, x.sign(), step / 2),
            (x.float() + x.float().sign() * (step / 2)).to(dtype))
    print(device, dtype, "matched all shapes and numerical edge cases")

  x = torch.ones((2, 3), device=device)
  rejects(ValueError, ops.clip_gradient, x.T)
  rejects(ValueError, ops.clip_gradient, x.clone().requires_grad_())
  rejects(ValueError, ops.clipped_step, x, x.reshape(3, 2), 0.1)
  rejects(TypeError, ops.clipped_step, x, x.double(), 0.1)
  rejects(TypeError, ops.clip_gradient, x.long())
  rejects(TypeError, ops.clipped_step, x, x, True)
  rejects(TypeError, ops.clip_gradient, object())
  if device == "cuda":
    rejects(ValueError, ops.clipped_step, x, x.cpu(), 0.1)
    rejects(ValueError, ops.clipped_step, x.cpu(), x, 0.1)
  # A failed conversion may already have consumed an earlier argument.
  # Its DLPack owner must be released along with the failed call.
  before = sys.getrefcount(x)
  for _ in range(100):
    rejects(TypeError, ops.clipped_step, x, x.double(), 0.1)
  equal(ops.clip_gradient(x), x)
  assert sys.getrefcount(x) == before


def train(ops, api, device, *, kernels=False, bf16=False):
  class Positional:
    @staticmethod
    def clipped_step(weight, gradient, rate, /):
      return ops.clipped_step(weight, gradient, rate)

  torch.manual_seed(74)
  if kernels:
    model = api.create_kernel_model(device, ops)
    control = kernel_control(model, device)
    fused = api.create_kernel_model(device, ops)
    fused.load_state_dict(model.state_dict())
  else:
    model = api.create_model(device)
    control = copy.deepcopy(model)
    fused = copy.deepcopy(model)
  x = torch.randint(256, (4, 16), device=device)
  y = torch.randint(256, (4, 16), device=device)
  losses = []
  for _ in range(5):
    control.zero_grad(set_to_none=True)
    with torch.autocast(x.device.type, dtype=torch.bfloat16, enabled=bf16):
      scores = reference(control, x)
      torch.testing.assert_close(api.logits(model, x), scores)
      torch.testing.assert_close(api.logits(fused, x), scores)
      expected = functional.cross_entropy(scores.transpose(1, 2), y)
    expected.backward()
    with torch.no_grad():
      for p in control.parameters():
        p.copy_(p - 0.1 * p.grad.clamp(-1, 1))
    if bf16:
      actual = api.train_clipped_sgd(model, Positional, x, y, 0.1, True)
      assert not torch.is_autocast_enabled(x.device.type)
    else:
      actual = api.train_clipped(model, Positional, x, y, 0.1)
    versions = {name: (p, p._version) for name, p in fused.named_parameters()}
    reused = api.train_clipped_fused(fused, ops, x, y, 0.1, bf16)
    assert not torch.is_autocast_enabled(x.device.type)
    assert not actual.requires_grad and not reused.requires_grad
    torch.testing.assert_close(reused, expected)
    torch.testing.assert_close(actual, expected)
    for name, p in model.named_parameters():
      other = control.get_parameter(name)
      updated = fused.get_parameter(name)
      original, version = versions[name]
      assert updated is original and updated._version == version + 1
      torch.testing.assert_close(updated.grad, other.grad)
      torch.testing.assert_close(updated, other)
      if device == "cpu":
        equal(updated, p)
        equal(updated.grad, p.grad)
      torch.testing.assert_close(p.grad, other.grad)
      torch.testing.assert_close(p, other)
    losses.append(actual.item())
  assert losses[-1] < losses[0]
  name = "kernel" if kernels else "default"
  print(device, name, "matched five positional and fused clipped SGD updates", losses)


def benchmark(ops, device):
  # Time identical eager expressions after setup. Include Python dispatch,
  # output allocation and synchronization at each sample boundary.
  n = 2**22
  w = torch.randn(n, device=device)
  g = torch.randn(n, device=device)
  runs = {
    "goo": lambda: ops.clipped_step(w, g, 0.125),
    "torch_eager": lambda: w - 0.125 * g.clamp(-1, 1),
  }
  equal(runs["goo"](), runs["torch_eager"]())
  measure(runs, device, f"{n} float32 values")


def benchmark_training(ops, api, device):
  torch.manual_seed(42)
  model = api.create_kernel_model(device, ops)
  control = kernel_control(model, device)
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
  baseline = torch.optim.AdamW(control.parameters(), lr=0.003)
  x = torch.randint(256, (16, 16), device=device)
  y = torch.randint(256, (16, 16), device=device)
  torch.testing.assert_close(api.logits(model, x), reference(control, x))

  def step():
    baseline.zero_grad(set_to_none=True)
    loss = functional.cross_entropy(reference(control, x).transpose(1, 2), y)
    loss.backward()
    baseline.step()
    return loss.detach()

  runs = {
    "goo": lambda: api.train_step(model, optimizer, x, y),
    "torch_eager": step,
  }
  measure(runs, device, "256 tokens, FP32 forward, backward and AdamW")
  for fn in runs.values():
    assert torch.isfinite(fn())


def measure(runs, device, description):
  times = {name: [] for name in runs}

  def synchronize():
    if device == "cuda":
      torch.cuda.synchronize()

  for i in range(13):
    for name in list(runs)[::1 if i % 2 else -1]:
      fn = runs[name]
      synchronize()
      start = time.perf_counter()
      for _ in range(8):
        fn()
      synchronize()
      if i >= 2:
        times[name].append((time.perf_counter() - start) * 1000 / 8)
  for name, samples in times.items():
    print(device, name, description, "median ms", round(statistics.median(samples), 4))


def profile_launch(ops):
  from torch.profiler import profile, ProfilerActivity

  w = torch.randn(200003, device="cuda")
  g = torch.randn_like(w)
  ops.clipped_step(w, g, 0.1)
  torch.cuda.synchronize()
  expected = w - 0.1 * g.clamp(-1, 1)
  for kwargs in [{}, {"out": w}]:
    with profile(activities=[ProfilerActivity.CPU, ProfilerActivity.CUDA]) as trace:
      out = ops.clipped_step(w, g, 0.1, **kwargs)
      torch.cuda.synchronize()
    names = [event.name for event in trace.events()]
    assert names.count("goo_kernel_clipped_step_f32") == 1, names
    assert not any("memcpy" in name.lower() for name in names), names
    assert (out is w) == bool(kwargs)
    equal(out, expected)
  print("one clipped_step launch with or without out, no copies in either CUDA trace")


def profile_updates(ops, api):
  from torch.profiler import profile, ProfilerActivity

  torch.manual_seed(1)
  for vocab in [256, 32768]:
    model = api.create_token_model("cpu", vocab)
    api.set_loss_layout(model, "flat")
    x = torch.randint(vocab, (16, 16))
    y = torch.randint(vocab, (16, 16))
    parameters = list(model.parameters())
    size = sum(p.numel() * p.element_size() for p in parameters)

    def count(update):
      update(model, ops, x, y, 0.125, False)
      with profile(activities=[ProfilerActivity.CPU], profile_memory=True) as trace:
        update(model, ops, x, y, 0.125, False)
      events = {event.key: event for event in trace.key_averages()}
      copies = events.get("aten::copy_")
      outputs = events.get("aten::new_empty")
      return (copies.count if copies else 0, outputs.count if outputs else 0,
        outputs.cpu_memory_usage if outputs else 0)

    old = count(api.train_clipped_sgd)
    new = count(api.train_clipped_fused)
    print(vocab, "copy_, new_empty, cumulative new_empty bytes", old, "to", new)
    assert tuple(a - b for a, b in zip(old, new)) == (len(parameters), len(parameters), size)


def profile_training(ops, api, bf16):
  from torch.profiler import profile, ProfilerActivity

  model = api.create_kernel_model("cuda", ops)
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
  x = torch.randint(256, (16, 16), device="cuda")
  y = torch.randint(256, (16, 16), device="cuda")
  api.train_adamw(model, optimizer, x, y, bf16)
  torch.cuda.synchronize()
  with profile(activities=[ProfilerActivity.CPU, ProfilerActivity.CUDA]) as trace:
    api.train_adamw(model, optimizer, x, y, bf16)
    torch.cuda.synchronize()
  launches = sorted(event.name for event in trace.events() if event.name.startswith("goo_"))
  storage = "bf16" if bf16 else "f32"
  assert launches == [
    f"goo_kernel_squared_relu_{storage}",
    "goo_sum_sum_squares_f32",
    f"goo_vjp_squared_relu_{storage}",
    "goo_vjp_sum_squares_f32",
  ], launches
  print("transformer forward and backward used", launches)


if __name__ == "__main__":
  torch.set_num_threads(1)
  ops = load("train_ops", sys.argv[1])
  model = load("byte_lm", sys.argv[2])
  device = sys.argv[3]
  bf16 = os.getenv("GOO_PRECISION") == "bf16"
  stream = torch.cuda.stream(torch.cuda.Stream()) if device == "cuda" else nullcontext()
  with stream:
    check(ops, device)
    check_outputs(ops, device)
    train(ops, model, device, bf16=bf16)
    train(ops, model, device, kernels=True, bf16=bf16)
    check_steps(model, device, ops, bf16=bf16)
    if "--benchmark" in sys.argv:
      benchmark(ops, device)
      benchmark_training(ops, model, device)
    if device == "cuda" and "--profile" in sys.argv:
      profile_launch(ops)
      profile_training(ops, model, bf16)
    if device == "cpu" and "--profile" in sys.argv:
      profile_updates(ops, model)
