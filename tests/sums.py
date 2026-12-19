"""Compare Goo's ordered row reductions and derivatives with independent tensor operations."""

from contextlib import nullcontext
from pathlib import Path
import sys

import torch

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import equal, load, measure, rejects


def ordered(values):
  partial = values.new_zeros((*values.shape[:-1], 32))
  for start in range(0, values.size(-1), 32):
    chunk = values[..., start:start + 32]
    partial[..., :chunk.size(-1)] += chunk
  while partial.size(-1) > 1:
    left, right = partial.chunk(2, dim=-1)
    partial = left + right
  return partial.squeeze(-1)


def check(ops, device, dtype):
  real = torch.float64 if dtype == torch.float64 else torch.float32
  for shape in [
    (0,), (0, 5), (2, 0, 1), (3, 4, 0), (1,), (7,), (2, 5, 31),
    (17, 32), (23, 33), (9, 257), (2, 3, 513), (3, 4097),
  ]:
    x = torch.randn(shape, device=device, dtype=dtype, requires_grad=True)
    y = torch.randn(x.numel() + 1, device=device, dtype=dtype)[1:].view(shape).requires_grad_()
    seed = torch.randn(shape[:-1], device=device, dtype=real)
    a = x.detach().to(real).requires_grad_()
    b = y.detach().to(real).requires_grad_()
    out = ops.sum_squares(x)
    assert out.is_contiguous()
    equal(out, ordered(a.detach().square()))
    torch.testing.assert_close(out, a.square().sum(-1))
    if shape[-1] == 0:
      assert not out.signbit().any()
    equal(torch.autograd.grad(out, x, seed)[0], (2 * a * seed.unsqueeze(-1)).to(dtype))
    equal(ops.dot(x.detach(), y.detach()), ordered(a.detach() * b.detach()))

    out = ops.squared_distance(x, y, 0.75)
    parts = (a - b).square() * 0.75
    equal(out, ordered(parts.detach()))
    reference = parts.sum(-1)
    torch.testing.assert_close(out, reference)
    got = torch.autograd.grad(out, (x, y), seed, retain_graph=True)
    expected = torch.autograd.grad(reference, (a, b), seed, retain_graph=True)
    for dx, da in zip(got, expected):
      equal(dx, da.to(dtype))
    got = torch.autograd.grad(out.sum(), (x, y))
    expected = torch.autograd.grad(reference.sum(), (a, b))
    for dx, da in zip(got, expected):
      equal(dx, da.to(dtype))

  x = torch.randn((3, 4, 17), device=device, dtype=dtype, requires_grad=True)
  seed = torch.randn((4, 3), device=device, dtype=real).T
  out = ops.squared_distance(1, x, 0.5)
  equal(torch.autograd.grad(out, x, seed)[0], ((x.to(real) - 1) * seed.unsqueeze(-1)).to(dtype))
  # A call to a sum inside another kernel computes just the contribution.
  equal(ops.square(x), x.to(real).square().to(dtype))
  equal(torch.autograd.grad(ops.square(x).sum(), x)[0], 2 * x)
  print(device, dtype, "matched ordered sums and gradients for empty, short and long rows")


def check_edges(ops, device):
  assert ops.sum_squares(3.) == 9. and ops.squared_distance(3., 1., 0.25) == 1.
  x = torch.ones(65536, dtype=torch.float16, device=device, requires_grad=True)
  equal(ops.sum_squares(x), torch.tensor(65536., device=device))
  # Use a wide seed whose product with a small input fits in float16.
  x = torch.full((2, 5), 0.125, device=device, dtype=torch.float16, requires_grad=True)
  seed = torch.tensor([65536., -65536.], device=device)
  equal(torch.autograd.grad(ops.sum_squares(x), x, seed)[0], (seed[:, None] / 4).expand_as(x).half())
  weight = torch.nn.Parameter(seed)
  dx, = torch.autograd.grad(ops.sum_squares(x), x, weight)
  equal(dx, (seed[:, None] / 4).expand_as(x).half())
  assert not dx.requires_grad and weight.grad is None

  # Column 16 cancels column 0 before column 1 is added.
  x = torch.zeros((2, 33), dtype=torch.float32, device=device)
  x[0, 0], x[0, 1], x[0, 16] = 2**24, 1, -(2**24)
  x[1, 0], x[1, 1], x[1, 32] = 2**24, 1, -(2**24)
  equal(ops.dot(x, 1), torch.ones(2, device=device))
  x = torch.tensor([[float("inf"), 0.], [float("nan"), 1.], [1., 2.]], device=device)
  equal(ops.sum_squares(x), x.square().sum(-1))
  x = torch.randn((2, 3), device=device, dtype=torch.float64, requires_grad=True)
  y = torch.randn_like(x, requires_grad=True)
  assert torch.autograd.gradcheck(ops.squared_distance, (x, y, 0.75), atol=1e-6, rtol=1e-5)
  rejects(ValueError, ops.dot, x, y)
  rejects(ValueError, ops.sum_squares, x[0, 0])
  rejects(ValueError, ops.sum_squares, x.T)
  rejects(ValueError, ops.squared_distance, x, y.reshape(3, 2), 1.)
  rejects(TypeError, ops.squared_distance, x, y.float(), 1.)
  rejects(TypeError, ops.sum_squares, x.int())
  if device == "cuda":
    rejects(ValueError, ops.squared_distance, x, y.cpu(), 1.)
  print(device, "widened sums and seeds, cancellation, finite differences and errors passed")


def benchmark(ops, device):
  x = torch.randn((4096, 1024), device=device)
  runs = {
    "goo": lambda: ops.sum_squares(x),
    "torch_eager": lambda: x.square().sum(-1),
  }
  torch.testing.assert_close(runs["goo"](), runs["torch_eager"]())
  measure(runs, device, "4096 by 1024 float32 row sums")


def profile_launch(ops):
  from torch.profiler import profile, ProfilerActivity

  x = torch.randn((71, 1013), device="cuda", requires_grad=True)
  seed = torch.ones((), device="cuda").expand(71)
  torch.autograd.grad(ops.sum_squares(x), x, seed)
  torch.cuda.synchronize()
  with profile(activities=[ProfilerActivity.CPU, ProfilerActivity.CUDA]) as trace:
    out = ops.sum_squares(x)
    torch.autograd.grad(out, x, seed)
    torch.cuda.synchronize()
  names = [event.name for event in trace.events()]
  assert names.count("goo_sum_sum_squares_f32") == 1, names
  assert names.count("goo_vjp_sum_squares_f32") == 1, names
  assert not any("memcpy" in name.lower() or "aten::contiguous" in name for name in names), names
  print("one row sum and one backward launch with no tensor copies or expanded seed allocation")


if __name__ == "__main__":
  torch.set_num_threads(1)
  torch.manual_seed(297)
  ops = load("sums", sys.argv[1])
  device = sys.argv[2]
  stream = torch.cuda.stream(torch.cuda.Stream()) if device == "cuda" else nullcontext()
  with stream:
    for dtype in (torch.float16, torch.bfloat16, torch.float32, torch.float64):
      check(ops, device, dtype)
    check_edges(ops, device)
    if "--benchmark" in sys.argv:
      benchmark(ops, device)
    if device == "cuda" and "--profile" in sys.argv:
      profile_launch(ops)
