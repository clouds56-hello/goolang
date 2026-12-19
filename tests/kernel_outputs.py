"""Check caller-supplied PyTorch destinations and autograd version tracking."""

from array import array
import gc
import sys
from unittest.mock import patch

import torch


def same(actual, expected):
  torch.testing.assert_close(actual, expected, rtol=0, atol=0, equal_nan=True)


def unchanged(kind, fn, *args, out):
  before = out.clone()
  version = None if out.is_inference() else out._version
  try:
    fn(*args, out=out)
  except kind:
    pass
  else:
    raise AssertionError((kind, fn, args, out))
  same(out, before)
  if version is not None:
    assert out._version == version


def reuse(ops, dtype, device):
  compute = torch.float64 if dtype == torch.float64 else torch.float32
  for shape in [(), (0,), (2, 0), (0, 4), (1,), (5, 7), (257,), (129, 259)]:
    w = torch.randn(shape, dtype=dtype, device=device)
    g = torch.randn_like(w) * 2
    old = w.clone()
    expected = (w.to(compute) - 0.125 * g.to(compute).clamp(-1, 1)).to(dtype)
    dst = torch.empty(w.numel() + 2, dtype=dtype, device=device).fill_(123)
    output = dst[1:-1].view(shape)
    before = output._version
    result = ops.clipped_step(w, g, 0.125, out=output)
    assert result is output and output._version == before + 1
    same(w, old)
    same(result, expected)
    assert dst[0].item() == dst[-1].item() == 123

    before = w._version
    assert ops.clipped_step(w, g, 0.125, out=w) is w
    assert w._version == before + 1
    same(w, expected)
    expected = (w.to(compute) + w.to(compute) * w.to(compute)).to(dtype)
    assert ops.scaled_add(w, w, w, out=w) is w
    assert w._version == before + 2
    same(w, expected)
    expected = ops.residual_relu(0.5, g, w)
    assert ops.residual_relu(0.5, g, w, out=g) is g
    same(g, expected)

    # Detached outputs also work for forward calculations of grad kernels.
    expected = ops.squared_relu(w)
    assert ops.squared_relu(w, out=w) is w
    same(w, expected)
    if shape:
      rows = torch.empty(shape[:-1], dtype=compute, device=device)
      before = rows._version
      assert ops.sum_squares(g, out=rows) is rows
      assert rows._version == before + 1
      same(rows, ops.sum_squares(g))

  values = torch.tensor([float("nan"), -float("inf"), float("inf"), -0.0, 0, -1, 1],
    dtype=dtype, device=device)
  expected = ops.clip_gradient(values)
  assert ops.clip_gradient(values, out=values) is values
  same(values, expected)
  assert torch.equal(values.signbit(), expected.signbit())


def invalid_calls(ops, device):
  class Derived(torch.Tensor):
    pass

  base = torch.arange(10, dtype=torch.float32, device=device)
  x, y = base[:5], base[5:]
  expected = x.clamp(-1, 1)
  assert ops.clip_gradient(x, out=y) is y
  same(y, expected)
  a, b = base[:6], base[4:]
  unchanged(ValueError, ops.clip_gradient, a, out=b)
  unchanged(ValueError, ops.clip_gradient, b, out=a)
  unchanged(ValueError, ops.clipped_step, a, b, 0.1, out=a)
  unchanged(ValueError, ops.clip_gradient, a, out=a.detach())
  unchanged(ValueError, ops.clip_gradient, a, out=torch.from_dlpack(a))
  unchanged(ValueError, ops.sum_squares, a.view(3, 2), out=a[:3])
  unchanged(ValueError, ops.sum_squares, a, out=a)
  unchanged(TypeError, ops.sum_squares, a.half().view(3, 2), out=a[:3].half())
  unchanged(ValueError, ops.clip_gradient, a, out=torch._neg_view(a.clone()))
  unchanged(TypeError, ops.clip_gradient, a, out=a.double())
  unchanged(TypeError, ops.clip_gradient, a, out=a.long())
  unchanged(TypeError, ops.clip_gradient, a, out=a.clone().as_subclass(Derived))
  unchanged(TypeError, ops.clip_gradient, a.as_subclass(Derived), out=a)
  unchanged(TypeError, ops.clip_gradient, a, out=torch.nn.Parameter(a.clone()))
  unchanged(TypeError, ops.squared_relu, torch.nn.Parameter(a.clone()), out=a)
  unchanged(ValueError, ops.clip_gradient, a, out=a.view(3, 2).clone())
  unchanged(ValueError, ops.clip_gradient, a.view(3, 2), out=a.view(2, 3).t())
  unchanged(TypeError, ops.clip_gradient, 1, out=a)
  unchanged(TypeError, ops.clip_gradient, array("f", range(6)), out=a)
  raw = array("f", range(6))
  try:
    ops.clip_gradient(a, out=raw)
  except TypeError:
    assert raw.tolist() == list(range(6))
  else:
    raise AssertionError("accepted a mix of tensor and buffer storage")
  unchanged(TypeError, ops.clipped_step, a, a, True, out=a)
  unchanged(OverflowError, ops.clipped_step, a, a, 1 << 2048, out=a)
  tracked = a.clone().requires_grad_()
  unchanged(ValueError, ops.squared_relu, tracked, out=a)
  unchanged(ValueError, ops.squared_relu, a, out=tracked)
  unchanged(ValueError, ops.clip_gradient, tracked, out=a)
  unchanged(ValueError, ops.clip_gradient, a, out=tracked)
  with torch.no_grad():
    unchanged(ValueError, ops.squared_relu, tracked, out=a)
    unchanged(ValueError, ops.squared_relu, a, out=tracked)
  with torch.inference_mode():
    frozen = a.clone()
  unchanged(ValueError, ops.clip_gradient, a, out=frozen)
  with torch.autograd.forward_ad.dual_level():
    dual = torch.autograd.forward_ad.make_dual(a.clone(), torch.ones_like(a))
    unchanged(ValueError, ops.clip_gradient, dual, out=a)
    unchanged(ValueError, ops.clip_gradient, a, out=dual)
    same(torch.autograd.forward_ad.unpack_dual(dual).tangent, torch.ones_like(a))
  if device == "cuda":
    unchanged(ValueError, ops.clip_gradient, a, out=a.cpu())
    unchanged(ValueError, ops.clip_gradient, a.cpu(), out=a)


def versions(ops, device):
  p = torch.nn.Parameter(torch.tensor([1.0, 2.0, 3.0], device=device))
  saved = p.square().sum()
  p.grad = torch.tensor([2.0, 0.5, -4.0], device=device)
  weight = p.detach()
  before = p._version
  with patch.object(torch.Tensor, "new_empty", side_effect=AssertionError("allocated a result")):
    result = ops.clipped_step(weight, p.grad, 0.25, out=weight)
  assert result is weight and p._version == before + 1
  same(p, torch.tensor([0.75, 1.875, 3.25], device=device))
  try:
    saved.backward()
  except RuntimeError as error:
    assert "modified by an inplace operation" in str(error)
  else:
    raise AssertionError("backward read a stale saved parameter")

  # A host failure while registering the mutation must happen before writes.
  with patch.object(torch.autograd.graph, "increment_version", side_effect=LookupError("version")):
    unchanged(LookupError, ops.clip_gradient, weight, out=weight)
  with torch.inference_mode():
    # A normal tensor retains its counter inside an inference context.
    before = weight._version
    assert ops.clip_gradient(weight, out=weight) is weight
    assert weight._version == before + 1
  destination = torch.zeros_like(weight)
  alias = weight.detach()
  original = torch.Tensor.__dlpack__
  exports = []

  def export(value, **kwargs):
    exports.append(id(value))
    if value is destination:
      raise LookupError("export failed")
    return original(value, **kwargs)

  with patch.object(torch.Tensor, "__dlpack__", export):
    assert ops.clip_gradient(weight, out=weight) is weight
    assert exports == [id(weight)]
    unchanged(LookupError, ops.clip_gradient, weight, out=destination)
    assert exports == [id(weight), id(weight), id(destination)]
  gc.collect()
  refs = [sys.getrefcount(x) for x in (weight, alias, destination)]
  for _ in range(100):
    unchanged(ValueError, ops.clip_gradient, weight, out=alias)
    assert ops.clip_gradient(weight, out=destination) is destination
  gc.collect()
  assert refs == [sys.getrefcount(x) for x in (weight, alias, destination)]


def check_outputs(ops, device):
  torch.manual_seed(719)
  for dtype in [torch.float16, torch.bfloat16, torch.float32, torch.float64]:
    reuse(ops, dtype, device)
  invalid_calls(ops, device)
  versions(ops, device)
  print(device, "tensor destinations matched all storage types, alias checks and saved gradients")
