"""Exercise an importable Goo module with the real TileLang and PyTorch."""
from pathlib import Path
import sys
from unittest.mock import patch

import torch

sys.path.insert(0, str(Path(sys.argv[1]).parent))
import tile_ops as ops

assert Path(ops.__file__).samefile(sys.argv[1])
device = sys.argv[2]
torch.manual_seed(17)


def rejects(kind, text, call):
  try:
    call()
  except kind as error:
    assert text in str(error), error
  else:
    raise AssertionError(f"expected {kind.__name__} containing {text}")


def compare(dtype, width):
  x = torch.randn((2, 3, width), device=device, dtype=dtype)
  w = torch.randn((width,), device=device, dtype=dtype)
  y = torch.randn_like(x)
  saved = x.clone()
  for eps in (1e-5, 0.2):
    expected = x.float() * (x.float().square().mean(-1, keepdim=True) + eps).rsqrt() * w.float()
    actual = ops.rms_norm(x, w, eps=eps)
    torch.testing.assert_close(actual, expected.to(dtype))
    assert actual.data_ptr() != x.data_ptr()
  torch.testing.assert_close(ops.softmax(x), x.float().softmax(-1).to(dtype))
  torch.testing.assert_close(ops.energy(x), x.float().square().sum(-1))
  torch.testing.assert_close(ops.low(x), x.float().min(-1).values)
  torch.testing.assert_close(ops.high(x), x.float().max(-1).values)
  edge = x.view(6, width).clone()
  edge[0, 0] = float("nan")
  edge[1, width // 2] = -float("nan")
  edge[2, -1] = float("nan")
  edge[3].fill_(float("inf"))
  edge[4].fill_(-float("inf"))
  torch.testing.assert_close(ops.low(edge), edge.float().amin(-1), equal_nan=True)
  torch.testing.assert_close(ops.high(edge), edge.float().amax(-1), equal_nan=True)
  torch.testing.assert_close(ops.update(x, 0.25, y), (x.float() - y.float() * 0.25).to(dtype))
  torch.testing.assert_close(ops.rms_norm(x.view(6, width), w, eps), actual.view(6, width))
  torch.testing.assert_close(x, saved)


assert "tilelang" not in sys.modules
x = torch.randn(2, 37, device=device)
w = torch.ones(37, device=device)
rejects(TypeError, "torch.Tensor", lambda: ops.softmax([1.0]))
rejects(ValueError, "last dimension", lambda: ops.softmax(x[:, :0]))
rejects(ValueError, "at least one dimension", lambda: ops.softmax(x[0, 0]))
rejects(ValueError, "contiguous", lambda: ops.softmax(x.t()))
rejects(ValueError, "contiguous", lambda: ops.softmax(x._neg_view()))
rejects(ValueError, "vector", lambda: ops.rms_norm(x, x, 1e-5))
rejects(ValueError, "vector", lambda: ops.rms_norm(x, w[:-1], 1e-5))
rejects(ValueError, "dtype and device", lambda: ops.rms_norm(x, w.half(), 1e-5))
rejects(ValueError, "float32", lambda: ops.softmax(x.long()))
rejects(ValueError, "same shape", lambda: ops.update(x, 1.0, x[0]))
rejects(ValueError, "gradient", lambda: ops.softmax(x.clone().requires_grad_()))
with torch.autograd.forward_ad.dual_level():
  dual = torch.autograd.forward_ad.make_dual(x, torch.ones_like(x))
  rejects(ValueError, "forward gradients", lambda: ops.softmax(dual))
assert ops.softmax(x[:0]).shape == (0, 37)
assert ops.energy(x[:0]).shape == (0,)
assert "tilelang" not in sys.modules
with patch("importlib.util.find_spec", return_value=None):
  rejects(ValueError, "tilelang==0.1.16", lambda: ops.softmax(x))
assert "tilelang" not in sys.modules

import tilelang

compile_kernel = tilelang.compile
compiled = []


def observe(func, **options):
  compiled.append((func, options))
  return compile_kernel(func, **options)


tilelang.compile = observe
try:
  # The shape, device, input dtype and kernel select a specialization.
  # Tensor identity, leading dimension layout and scalar values do not.
  for eps in (0.01, 0.1):
    expected = x * (x.square().mean(-1, keepdim=True) + eps).rsqrt()
    torch.testing.assert_close(ops.rms_norm(x.clone(), w, eps), expected)
    torch.testing.assert_close(ops.rms_norm(x.view(1, 2, 37), w, eps)[0], expected)
  assert len(compiled) == 1
  func, options = compiled[0]
  assert isinstance(func, tilelang.tvm.tirx.PrimFunc)
  assert options["target"] == {"cpu": "c", "cuda": "cuda", "npu": "ascend"}[device]
  if device == "cuda":
    assert "T.reduce(" in func.script()
  else:
    assert 'alloc_buffer((1,), scope="local")' in func.script()
  if device == "cpu":
    # Large scratch buffers are passed to the generated C function.
    # One workspace suffices because the rows run serially.
    width = 65537
    large = torch.ones(2, width)
    large[1].fill_(2)
    torch.testing.assert_close(ops.energy(large), torch.tensor([width, 4 * width], dtype=x.dtype))
    assert "work0_handle" in compiled[-1][0].script()

  for dtype in (torch.float32, torch.float16, torch.bfloat16):
    compare(dtype, 37)
  compare(torch.float32, 256)
  # Width exceeds a single thread block and has a tail.
  uneven = torch.randn(3, 257, device=device)
  torch.testing.assert_close(ops.softmax(uneven), uneven.softmax(-1))
  # Offset views can be contiguous but unsafe to read with vector loads.
  wide = torch.randn(2, 512, device=device)
  padded = torch.randn(513, device=device)
  for weight in (padded[:-1], padded[1:]):
    want = wide * (wide.square().mean(-1, keepdim=True) + 0.1).rsqrt() * weight
    torch.testing.assert_close(ops.rms_norm(wide, weight, 0.1), want)
  if device == "cuda":
    assert "coalesced_width" in compiled[-1][0].script()
  for width in (37, 512):
    data = torch.randn(3, width, device=device)
    rows = torch.arange(3, device=device)[:, None]
    cols = torch.arange(width, device=device)
    torch.testing.assert_close(ops.staged(data), (data + rows) * data + cols)
    if device == "cuda" and width == 512:
      tir = compiled[-1][0].script()
      assert 'scope="shared' in tir and tir.count("T.copy(") == 3, tir
  # A vector input yields a rank-zero tensor. The padded lanes are
  # neutral even for maxima below zero and minima above zero.
  v = torch.arange(1, 38, dtype=torch.float32, device=device)
  torch.testing.assert_close(ops.low(v), v.min())
  torch.testing.assert_close(ops.softmax(-v), (-v).softmax(-1))
  torch.testing.assert_close(ops.energy(v), v.square().sum())
  with torch.no_grad():
    torch.testing.assert_close(ops.softmax(x.requires_grad_()), x.softmax(-1))
  x = x.detach()
  torch.testing.assert_close(ops.affine(w, 0.5, x, 1.25), 0.5 * x + 1.25 * w)
  expected = (-x.abs()).tanh() + (x.abs() + 0.2).log() - (x.abs() + 1).sqrt()
  torch.testing.assert_close(ops.math_ops(x), expected)
  torch.testing.assert_close(ops.identifiers(x), (x + 1).square() + (x + 1))
  marker = {"cpu": 0, "cuda": 1, "npu": 2}[device]
  if device == "cuda":
    model = torch.cuda.get_device_name().lower()
    if "rtx 3080 ti" in model:
      marker = 3
    elif "b200" in model.split():
      marker = 4
    rejects(ValueError, "dtype and device", lambda: ops.rms_norm(x, w.cpu(), 1e-5))
    # Reuse warmed kernels on a separate stream.
    stream = torch.cuda.Stream()
    stream.wait_stream(torch.cuda.current_stream())
    with torch.cuda.stream(stream):
      result = ops.softmax(x * 1.5)
    torch.cuda.current_stream().wait_stream(stream)
    torch.testing.assert_close(result, (x * 1.5).softmax(-1))
  torch.testing.assert_close(ops.marker(x), x + marker)
finally:
  tilelang.compile = compile_kernel

print("TileLang kernels passed", device)
