"""Check native first-order derivatives using PyTorch and finite differences."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext
import gc
from pathlib import Path
import sys
import weakref

import torch

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import equal, load, rejects


def compare(ops, device, dtype):
  real = torch.float64 if dtype == torch.float64 else torch.float32
  for shape in [(), (0,), (7, 0), (1,), (7, 5), (257,), (259, 513)]:
    x = torch.randn(shape, dtype=dtype, device=device, requires_grad=True)
    g = torch.randn(x.numel() + 1, dtype=dtype, device=device)[1:].view(shape).requires_grad_()
    seed = torch.randn_like(x)
    y = ops.gated_square(x, g)
    a = x.detach().to(real).requires_grad_()
    b = g.detach().to(real).requires_grad_()
    reference = torch.relu(a).square() * b
    equal(y, reference.to(dtype))
    dx, dg = torch.autograd.grad(y, (x, g), seed, retain_graph=True)
    da, db = torch.autograd.grad(reference, (a, b), seed.to(real), retain_graph=True)
    equal(dx, da.to(dtype))
    equal(dg, db.to(dtype))
    dx, dg = torch.autograd.grad(y.sum(), (x, g))
    da, db = torch.autograd.grad(reference.sum(), (a, b))
    equal(dx, da.to(dtype))
    equal(dg, db.to(dtype))
    assert dx.is_contiguous() and dg.is_contiguous()
    assert dx.shape == x.shape and dg.shape == g.shape

  x = torch.tensor([-3., -0., 0., 1., 2.], device=device, dtype=dtype, requires_grad=True)
  y = ops.gated_square(x, 0.5)
  equal(torch.autograd.grad(y.sum(), x)[0], x.relu())
  y = ops.gated_square(2, x)
  equal(torch.autograd.grad(y.sum(), x)[0], torch.full_like(x, 4.))
  y = ops.gated_square(x, x)
  equal(torch.autograd.grad(y.sum(), x)[0], 3 * x.relu().square())
  y = ops.constant(x)
  equal(torch.autograd.grad(y.sum(), x)[0], torch.zeros_like(x))
  print(device, dtype, "matched scalar broadcasts, repeated inputs, shapes and seeds")


def check_branches(ops, device):
  def combine(x, y, scale):
    t = x * y
    t = torch.where(t > 0, t * x, -t)
    return torch.where(x < -1, torch.where(y >= 0, -y * x, x + x * scale), t * scale + y.abs())

  def nested(x, y):
    z = y.relu().square() * x
    return torch.where(x > 0, torch.where(y == 0, x, z - x.relu().square() * y), z * z * z)

  def values(items):
    return torch.tensor(items, dtype=torch.float64, device=device, requires_grad=True)

  x = values([-1.5, -1.5, -0.5, 0.25, 0.5, 2.5])
  y = values([-0.5, 1.75, 0.375, 0.625, -1.25, 2.0])
  z = values([0.75, 1.5, -0.125, 0.375, 1.25, -0.25])
  for fn, reference, args in [
    (ops.combine, combine, (x, y, z)),
    (ops.nested, nested, (x, y)),
  ]:
    assert torch.autograd.gradcheck(fn, args, atol=1e-6, rtol=1e-5)
    out = fn(*args)
    control = reference(*args)
    equal(out, control)
    seed = torch.arange(12, dtype=x.dtype, device=device)[1::2]
    assert not seed.is_contiguous()
    got = torch.autograd.grad(out, args, seed)
    expected = torch.autograd.grad(control, args, seed)
    for a, b in zip(got, expected):
      torch.testing.assert_close(a, b)
  # Compare the chosen branch at exact boundaries without finite differences.
  x, y = values([-1., 0., 1., 2.]), values([0., 0., 0., -0.])
  for fn, reference in [(ops.nested, nested), (ops.combine, combine)]:
    args = (x, y) if fn == ops.nested else (x, y, 0.5)
    got = torch.autograd.grad(fn(*args).sum(), (x, y))
    expected = torch.autograd.grad(reference(*args).sum(), (x, y))
    for a, b in zip(got, expected):
      equal(a, b)
  print(device, "finite differences, early returns, branches, helper calls and abs(0) passed")


def check_graph(ops, device):
  x = torch.nn.Parameter(torch.ones((3, 5), device=device))
  gain = torch.randn_like(x)
  with torch.no_grad():
    assert not ops.gated_square(x, gain).requires_grad
  with torch.inference_mode():
    assert not ops.gated_square(x, gain).requires_grad
  assert not ops.gated_square(x.detach(), gain).requires_grad
  rejects(ValueError, ops.scale_by_square, x.detach().requires_grad_(), gain)
  rejects(ValueError, ops.gated_square, x.T, gain.T)
  rejects(ValueError, ops.gated_square, x, gain.reshape(5, 3))
  rejects(TypeError, ops.gated_square, x, gain.double())
  rejects(TypeError, ops.gated_square, x, True)
  if device == "cuda":
    rejects(ValueError, ops.gated_square, x, gain.cpu())

  # Even an input that needs no gradient can affect another gradient.
  y = ops.gated_square(x, gain)
  gain.add_(1)
  try:
    y.sum().backward()
  except RuntimeError as error:
    assert "modified by an inplace operation" in str(error), error
  else:
    raise AssertionError("an in-place mutation went undetected")
  try:
    torch.autograd.grad(ops.nested(x, gain).sum(), x, create_graph=True)
  except RuntimeError as error:
    assert "first-order" in str(error), error
  else:
    raise AssertionError("expected a first-order diagnostic")

  packed = []
  unpacked = []

  def pack(tensor):
    packed.append(tensor.shape)
    return tensor.detach().clone()

  def unpack(tensor):
    unpacked.append(tensor.shape)
    return tensor

  with torch.autograd.graph.saved_tensors_hooks(pack, unpack):
    y = ops.gated_square(x, gain)
  assert packed == [x.shape, gain.shape]
  equal(torch.autograd.grad(y.sum(), x)[0], gain * 2)
  assert unpacked == packed
  rejects(RuntimeError, y.sum().backward)

  # Retain the graph for a second pass with a transposed gradient.
  seed = torch.randn((5, 3), device=device).T
  y = ops.gated_square(x, gain)
  equal(torch.autograd.grad(y, x, seed, retain_graph=True)[0], 2 * (gain * seed))
  equal(torch.autograd.grad(y.sum(), x)[0], 2 * gain)

  # A caller can also supply a Parameter as the incoming gradient.
  weight = torch.nn.Parameter(seed)
  dx, = torch.autograd.grad(ops.gated_square(x, gain), x, weight)
  equal(dx, 2 * (gain * seed))
  assert not dx.requires_grad and weight.grad is None

  if device == "cpu":
    def worker(loss):
      return torch.autograd.grad(loss, x)[0]

    losses = [ops.gated_square(x, gain).sum() for _ in range(20)]
    with ThreadPoolExecutor(max_workers=4) as pool:
      for dx in pool.map(worker, losses):
        equal(dx, 2 * gain)

  refs = weakref.WeakSet()
  for _ in range(100):
    item = torch.ones(7, device=device, requires_grad=True)
    refs.add(item)
    ops.gated_square(item, 2.0).sum().backward()
    equal(item.grad, torch.full_like(item, 4.))
    rejects(TypeError, ops.gated_square, item, False)
    del item
  gc.collect()
  assert len(refs) == 0
  print(device, "graph lifecycle, saved-tensor hooks, input validation and error recovery passed")


def profile_launch(ops):
  from torch.profiler import profile, ProfilerActivity

  x = torch.randn(200003, device="cuda", requires_grad=True)
  g = torch.randn_like(x, requires_grad=True)
  seed = torch.ones((), device="cuda").expand_as(x)
  torch.autograd.grad(ops.gated_square(x, g), (x, g), seed)
  torch.cuda.synchronize()
  with profile(activities=[ProfilerActivity.CPU, ProfilerActivity.CUDA]) as trace:
    out = ops.gated_square(x, g)
    torch.autograd.grad(out, (x, g), seed)
    torch.cuda.synchronize()
  names = [event.name for event in trace.events()]
  assert names.count("goo_kernel_gated_square_f32") == 1, names
  assert names.count("goo_vjp_gated_square_f32") == 1, names
  assert not any("memcpy" in name.lower() or "aten::contiguous" in name for name in names), names
  print("one forward and one backward launch for two gradients, no copies or materialized seed")


if __name__ == "__main__":
  torch.set_num_threads(1)
  torch.manual_seed(711)
  ops = load("gradients", sys.argv[1])
  device = sys.argv[2]
  stream = torch.cuda.stream(torch.cuda.Stream()) if device == "cuda" else nullcontext()
  with stream:
    for dtype in (torch.float16, torch.bfloat16, torch.float32, torch.float64):
      compare(ops, device, dtype)
    check_branches(ops, device)
    check_graph(ops, device)
    if device == "cuda" and "--profile" in sys.argv:
      profile_launch(ops)
