"""Compare the compiled Goo package with independent PyTorch expressions."""
import math
import os
from pathlib import Path
import sys
from unittest.mock import patch

import torch
import torch.nn.functional as functional

module = Path(sys.argv[1]).resolve()
device = sys.argv[2]
runtime = os.environ.get("GOO_TEST_PYTHON_RUNTIME")
if runtime:
  sys.path.insert(0, runtime)
sys.path.insert(0, str(module.parent))

import transformer_kernels as ops

assert Path(ops.__file__).samefile(module)
torch.manual_seed(717)


def expect_error(message, call):
  try:
    call()
  except ValueError as error:
    assert message in str(error), error
  else:
    raise AssertionError(f"expected {message}")


def sample(shape, dtype, offset=0):
  flat = torch.randn(math.prod(shape) + offset, dtype=dtype, device=device)
  return flat[offset:].view(shape)


def check_boundary():
  # Each failure should be caught before the first JIT invocation.
  x = sample((4, 7), torch.float32)
  expect_error("rank for tile input a, expected 2, found 1", lambda: ops.add(x[0], x))
  expect_error("dimension n", lambda: ops.add(x, x[:, :6].contiguous()))
  expect_error("dimension k at b.shape[0], expected 7, found 4", lambda: ops.matmul(x, x))
  expect_error("nonempty", lambda: ops.add(x[:0], x[:0]))
  expect_error("dtype", lambda: ops.add(x, x.half()))
  expect_error("contiguous", lambda: ops.add(x.t(), x.t()))
  expect_error("strides", lambda: ops.add(x, x[:1].expand_as(x)))
  with torch.autograd.forward_ad.dual_level():
    dual = torch.autograd.forward_ad.make_dual(x, torch.ones_like(x))
    expect_error("forward gradients", lambda: ops.add(dual, x))
  expect_error("gradient", lambda: ops.add(x.clone().requires_grad_(), x))
  expect_error("dimension n", lambda: ops.mhc_sinkhorn(x[None], 1e-6))
  q = sample((1, 2, 7, 16), torch.float16)
  expect_error("dimension kv_heads", lambda: ops.flash_fwd(q, q[:, :1], q, 0.25, False))
  odd = sample((1, 3, 7, 16), torch.float16)
  expect_error("divisible by kv_heads", lambda: ops.flash_fwd(odd, q, q, 0.25, False))
  wrong = q.new_zeros(1, 2, 7)
  expect_error("dtype", lambda: ops.flash_dq(q, q, q, q, q, wrong, 0.25, False))
  assert "tilelang" not in sys.modules


def check_products(dtype, offset):
  # All three dimensions have tails. One input may start at an odd address.
  a = sample((33, 39), dtype, offset)
  b = sample((39, 51), dtype)
  saved = a.clone()
  ref = a.float() @ b.float()
  atol = 0.04 if dtype == torch.float32 and device == "cuda" else 0.002
  torch.testing.assert_close(ops.matmul(a, b), ref.to(dtype), atol=atol, rtol=0.01)
  nt = ops.gemm_nt(a, b.t().contiguous())
  torch.testing.assert_close(nt, ref.to(dtype), atol=atol, rtol=0.01)
  torch.testing.assert_close(a, saved)
  assert nt.data_ptr() != a.data_ptr()
  up = torch.randn_like(a)
  torch.testing.assert_close(ops.add(a, up), a + up)
  g = torch.randn_like(a)
  gate_leaf = a.float().detach().requires_grad_()
  up_leaf = up.float().detach().requires_grad_()
  expected = functional.silu(gate_leaf) * up_leaf
  dg, du = torch.autograd.grad(expected, (gate_leaf, up_leaf), g.float())
  for actual, reference in zip(
    (ops.swiglu(a, up), *ops.swiglu_bwd(a, up, g)), (expected, dg, du), strict=True
  ):
    torch.testing.assert_close(actual, reference.to(dtype), atol=0.001, rtol=0.01)

  if dtype == torch.float32 and module.suffix == ".pyc":
    check_warm_launch(a, up)


def check_warm_launch(x, y):
  state = vars(ops)["$python.$tile_cache"]
  if runtime:
    assert "launch" in state
  if "launch" not in state:
    return
  launch = state["launch"]
  hits = []

  def observe(*args):
    result = launch(*args)
    hits.append(result is not None)
    return result

  with patch.dict(state, launch=observe):
    # Reuse the row and block plans with new pointers and leading axes.
    torch.testing.assert_close(ops.add(y, x), x + y)
    actual = ops.swiglu(x[None], y[None])
    torch.testing.assert_close(actual[0], functional.silu(x) * y)
    assert hits == [device == "cuda"] * 2
    hits.clear()
    # Matching shape and alignment alone cannot authorize a launch.
    expect_error("gradient", lambda: ops.add(x, y.detach().requires_grad_()))
    expect_error("negative", lambda: ops.add(x, y._neg_view()))
    expect_error("same shape", lambda: ops.swiglu(x, y[None]))
    with torch.autograd.forward_ad.dual_level():
      dual = torch.autograd.forward_ad.make_dual(x, y)
      expect_error("forward gradients", lambda: ops.swiglu(dual, y))
    assert hits == [False] * 4


def check_layouts():
  import tilelang
  # Same shape and pointer alignment, different pitches. Inspect the
  # arguments crossing the JIT boundary to catch implicit copies.
  compile_kernel = tilelang.compile
  calls = []

  def observe(*args, **kwargs):
    kernel = compile_kernel(*args, **kwargs)

    def launch(a, b):
      calls.append((a.data_ptr(), a.stride()))
      return kernel(a, b)

    return launch

  y = sample((35, 13), torch.float32)
  with patch.object(tilelang, "compile", side_effect=observe) as compiler:
    for pitch in (17, 21, 17):
      x = sample((35, pitch), torch.float32)[:, :13]
      torch.testing.assert_close(ops.add(x, y), x + y)
      assert calls[-1] == (x.data_ptr(), x.stride())
    assert compiler.call_count == 2
    # A warm plan still checks every tensor, including axes shared with x.
    expect_error("dimension n", lambda: ops.add(x, y[:, :-1].contiguous()))
    expect_error("rank", lambda: ops.add(x, y.unsqueeze(0)))
    expect_error("dtype", lambda: ops.add(x, y.half()))
    expect_error("gradient", lambda: ops.add(x, y.detach().requires_grad_()))
    expect_error("strides", lambda: ops.add(x, y[:1].expand_as(y)))
    expect_error("contiguous", lambda: ops.add(x, y.t().contiguous().t()))
    assert compiler.call_count == 2 and len(calls) == 3

  # Same pitch and extent, but one view starts four bytes into storage.
  # Only the aligned rows can use vectorized CUDA transfers.
  other = sample((35, 32), torch.float32)
  storage = sample((35, 48), torch.float32)
  with patch.object(tilelang, "compile", side_effect=observe) as compiler:
    for offset in (0, 1, 0, 1):
      view = storage[:, offset:offset + 32]
      torch.testing.assert_close(ops.add(view, other), view + other)
      assert calls[-1] == (view.data_ptr(), view.stride())
    assert compiler.call_count == (2 if device == "cuda" else 1)
  if device == "cuda":
    stream = torch.cuda.Stream()
    stream.wait_stream(torch.cuda.current_stream())
    with torch.cuda.stream(stream):
      result = ops.add(x, y)
    torch.cuda.current_stream().wait_stream(stream)
    torch.testing.assert_close(result, x + y)


def check_sinkhorn(n):
  # Negative logits exercise the maximum identity in the padded lanes.
  logits = torch.randn(11, n, n, device=device) * 3.0 - 1000.0
  eps = 1e-6
  expected = logits.softmax(-1) + eps
  expected = expected / (expected.sum(-2, keepdim=True) + eps)
  for _ in range(9):
    expected = expected / (expected.sum(-1, keepdim=True) + eps)
    expected = expected / (expected.sum(-2, keepdim=True) + eps)
  torch.testing.assert_close(ops.mhc_sinkhorn(logits, eps), expected)


def reference(inputs, grad, scale, causal):
  q, k, v = leaves = [x.float().detach().requires_grad_() for x in inputs]
  scores = q @ k.transpose(-2, -1) * scale
  m, n = scores.shape[-2:]
  if causal:
    # Align the final query with the final key, including cross-attention.
    future = torch.ones(m, n, dtype=torch.bool, device=device).triu(n - m + 1)
    scores = scores.masked_fill(future, -math.inf)
  lse = scores.logsumexp(-1)
  empty = lse.isneginf().unsqueeze(-1)
  weights = scores.masked_fill(empty, 0.0).softmax(-1).masked_fill(empty, 0.0)
  out = weights @ v
  return out, lse, *torch.autograd.grad(out, leaves, grad.float())


def check_attention(dtype, m, n, dim, causal, offset=0):
  q, k, v = inputs = [sample((2, 2, s, dim), dtype, offset) for s in (m, n, n)]
  grad = torch.randn_like(q)
  scale = 1.0 / math.sqrt(dim)
  expected = reference(inputs, grad, scale, causal)
  out, lse = ops.flash_fwd(q, k, v, scale, causal)
  assert out.transpose(1, 2).flatten(2).data_ptr() == out.data_ptr()
  assert out.data_ptr() != q.data_ptr() and lse.is_contiguous()
  assert lse.dtype == torch.float32 and lse.shape == q.shape[:-1]
  dq, delta = ops.flash_dq(q, k, v, grad, out, lse, scale, causal)
  torch.testing.assert_close(delta, (out.float() * grad.float()).sum(-1))
  dk, dv = ops.flash_dkv(q, k, v, grad, lse, delta, scale, causal)
  gradients = dq, dk, dv
  for name, actual, ref in zip(
    ("out", "lse", "dq", "dk", "dv"), (out, lse, *gradients), expected, strict=True
  ):
    assert actual.dtype == (torch.float32 if name == "lse" else dtype)
    if dtype == torch.float32 and device == "cpu":
      torch.testing.assert_close(actual, ref, atol=2e-5, rtol=2e-5)
    else:
      atol = 0.02 if dtype == torch.bfloat16 else 0.004
      torch.testing.assert_close(actual.float(), ref, atol=atol, rtol=0.02)


def check_swiglu():
  for shape in [(2, 3, 39), (17,), (0, 9)]:
    gate, up = [sample(shape, torch.float16).requires_grad_() for _ in range(2)]
    result = ops.SwiGLU.apply(gate, up)
    expected = functional.silu(gate.float()) * up.float()
    torch.testing.assert_close(result, expected.half(), atol=0.001, rtol=0.002)
    # Summing supplies an expanded incoming gradient.
    actual = torch.autograd.grad(result.sum(), (gate, up), create_graph=True)
    ref = torch.autograd.grad(expected.sum(), (gate, up))
    for value, want in zip(actual, ref, strict=True):
      assert value.shape == gate.shape and not value.requires_grad
      torch.testing.assert_close(value, want, atol=0.001, rtol=0.002)


def check_grouped_attention(kv_heads, length, dtype, causal):
  # Strided projections keep physical KV heads, including in the saved state.
  def project(heads):
    data = sample((2, length, heads, 32), dtype)
    return data.transpose(1, 2).requires_grad_()

  inputs = project(4), project(kv_heads), project(kv_heads)
  expected = functional.scaled_dot_product_attention(
    *(x.float() for x in inputs), is_causal=causal, enable_gqa=True
  )
  result = ops.flash_attention(*inputs, causal)
  saved = result.grad_fn.saved_tensors
  assert [x.data_ptr() for x in saved[:3]] == [x.data_ptr() for x in inputs]
  assert saved[1].shape[1] == saved[2].shape[1] == kv_heads
  dy = sample((2, length, 4, 32), dtype).transpose(1, 2)
  grads = torch.autograd.grad(result, inputs, dy)
  reference_grads = torch.autograd.grad(expected, inputs, dy.float())
  for actual, want in zip((result, *grads), (expected, *reference_grads), strict=True):
    atol = 0.02 if dtype == torch.bfloat16 else 0.005
    torch.testing.assert_close(actual.float(), want.float(), atol=atol, rtol=0.02)


def check_streaming():
  # A new maximum in the second key tile must rescale the first tile.
  import tilelang
  q = torch.ones(1, 1, 5, 16, device=device)
  k = torch.ones(1, 1, 67, 16, device=device)
  k[:, :, :32].fill_(-100.0)
  k[:, :, 32:64].fill_(100.0)
  v = torch.arange(67, device=device).float().view(1, 1, -1, 1).repeat(1, 1, 1, 16)
  with patch.object(tilelang, "compile", wraps=tilelang.compile) as compile_func:
    for scale, causal in [(0.25, False), (0.125, False), (0.0, False), (-0.25, False), (0.125, True)]:
      out, lse = ops.flash_fwd(q, k, v, scale, causal)
      expected = reference((q, k, v), q, scale, causal)
      torch.testing.assert_close(out, expected[0], rtol=1e-5, atol=1e-5)
      torch.testing.assert_close(lse, expected[1], rtol=1e-5, atol=1e-5)
    assert compile_func.call_count == 2
    if device == "cuda":
      tir = compile_func.call_args.args[0].script()
      assert tir.count("T.gemm(") == 2 and tir.count("T.reduce(") == 2


def check_wide_attention():
  # The first query tile sees no keys. The last tile needs both stages.
  q, k, v = inputs = [
    sample((1, 2, s, 32), torch.float16).requires_grad_() for s in (192, 128, 128)
  ]
  grad = torch.randn_like(q)
  expected, logs, *grads = reference(inputs, grad, 1.0 / math.sqrt(32), True)
  with patch.object(torch.cuda.Event, "elapsed_time", side_effect=AssertionError("unexpected tuning")):
    out = ops.flash_attention(q, k, v, True)
    *saved, lse = out.grad_fn.saved_tensors
    assert [x.data_ptr() for x in saved] == [x.data_ptr() for x in (*inputs, out)]
    got = torch.autograd.grad(out, inputs, grad)
  assert out.transpose(1, 2).is_contiguous()
  assert out[:, :, :64].count_nonzero() == got[0][:, :, :64].count_nonzero() == 0
  assert lse[:, :, :64].isneginf().all()
  for actual, target in zip((out, lse, *got), (expected, logs, *grads), strict=True):
    torch.testing.assert_close(actual.float(), target, atol=0.005, rtol=0.02)


def check_training(length, replay=False):
  import byte_lm as lm

  assert Path(lm.__file__).parent == module.parent
  torch.manual_seed(51)
  config = dict(vocab_size=64, context=length, layers=2, width=64, ff_width=128, heads=2)
  model = lm.create_transformer(device, config)
  control = lm.create_transformer(device, config)
  control.load_state_dict(model.state_dict())
  lm.set_attention(model, "sdpa", kernel=ops.flash_attention)
  lm.set_attention(control, "sdpa")
  opt = torch.optim.AdamW(model.parameters(), lr=0.001, capturable=replay)
  ref = torch.optim.AdamW(control.parameters(), lr=0.001, capturable=replay)
  ids = torch.randint(64, (2, length + 1), device=device)
  batch = ids[:, :-1], ids[:, 1:], device == "cuda"

  def compare(actual, expected, tol):
    a, b = [torch.cat([t.detach().float().flatten() for t in values]) for values in (actual, expected)]
    assert (a - b).norm() <= tol * b.norm()

  def check_update(loss, step):
    target = lm.train_adamw(control, ref, *batch)
    torch.testing.assert_close(loss, target, rtol=0, atol=0.002 if device == "cuda" else 1e-5)
    params = list(model.parameters())
    expected = list(control.parameters())
    tol = 0.02 if device == "cuda" else 0.0001
    compare([p.grad for p in params], [p.grad for p in expected], tol)
    compare(params, expected, 0.002 if device == "cuda" else 0.0001)
    for field in ("exp_avg", "exp_avg_sq"):
      compare([opt.state[p][field] for p in params], [ref.state[p][field] for p in expected], tol)
    assert (torch.stack([opt.state[p]["step"] for p in params]) == step).all()

  for step in range(1, 4):
    # Recompute both layers in backward on the third update.
    lm.set_activation_checkpointing(model, step == 3)
    with patch.object(ops.FlashAttention, "forward", wraps=ops.FlashAttention.forward) as launch:
      loss = lm.train_adamw(model, opt, *batch)
      assert launch.call_count == (4 if step == 3 else 2)
    check_update(loss, step)

  if replay:
    # Capture the entire update, including both gradients and AdamW.
    # Changing the IDs catches accidental reuse of warm-up data.
    lm.set_activation_checkpointing(model, False)
    graph = torch.cuda.CUDAGraph()
    with torch.cuda.graph(graph, stream=torch.cuda.current_stream()):
      loss = lm.train_adamw(model, opt, *batch)
    for step in range(4, 7):
      ids.random_(0, 64)
      graph.replay()
      check_update(loss, step)


def check_autograd():
  cls = ops.FlashAttention
  assert issubclass(cls, torch.autograd.Function)
  assert cls.__module__ == "transformer_kernels"
  assert all(isinstance(vars(cls)[name], staticmethod) for name in ("forward", "backward"))
  dtype = torch.float16 if device == "cuda" else torch.float32
  packed = sample((1, 47, 3, 2, 32), dtype).requires_grad_()
  inputs = packed.permute(2, 0, 3, 1, 4).unbind(0)
  saved = []

  def record(x):
    saved.append((tuple(x.shape), x.data_ptr()))
    return x

  with torch.autograd.graph.saved_tensors_hooks(record, lambda x: x):
    actual = cls.apply(*inputs, True)
  assert actual.grad_fn.causal is True
  assert actual.grad_fn.scale == 1.0 / math.sqrt(32)
  assert [s for s, _ in saved] == [(1, 2, 47, 32)] * 4 + [(1, 2, 47)], saved
  assert [p for _, p in saved[:4]] == [x.data_ptr() for x in (*inputs, actual)]
  # The output projection transposes its gradient. A scalar loss can
  # also supply a broadcast gradient with zero strides.
  dy = sample((1, 47, 2, 32), dtype).transpose(1, 2)
  expected = functional.scaled_dot_product_attention(
    *(x.float() for x in inputs), is_causal=True
  )
  for grad in (dy, dy.new_ones(()).expand_as(dy), dy.new_ones((*dy.shape[:-1], 64))[..., ::2]):
    got, = torch.autograd.grad(actual, packed, grad, retain_graph=True)
    ref, = torch.autograd.grad(expected, packed, grad.float(), retain_graph=True)
    torch.testing.assert_close(got, ref, atol=0.005, rtol=0.02)

  # The Goo entry point also uses apply. A custom backward computes
  # first derivatives only, even under create_graph=True.
  result = ops.flash_attention(*inputs, False)
  target = functional.scaled_dot_product_attention(*(x.float() for x in inputs))
  result.float().sum().backward(retain_graph=True)
  ref, = torch.autograd.grad(target.sum(), packed)
  torch.testing.assert_close(packed.grad, ref, atol=0.005, rtol=0.02)
  first, = torch.autograd.grad(result, packed, dy, create_graph=True)
  assert not first.requires_grad


check_boundary()
check_layouts()
for dtype in (torch.float32, torch.float16, torch.bfloat16):
  check_products(dtype, int(dtype == torch.float16))
for size in (4, 7):
  check_sinkhorn(size)
check_streaming()
check_attention(torch.float32, 47, 63, 32, False)
check_attention(torch.float16, 47, 63, 32, True)
check_attention(torch.bfloat16, 33, 65, 64, True)
check_attention(torch.float16, 71, 17, 37, True, offset=1)
check_autograd()
check_swiglu()
check_grouped_attention(2, 39, torch.float16, True)
check_grouped_attention(1, 64, torch.bfloat16, False)
check_training(65)
if device == "cuda":
  check_wide_attention()
  with torch.cuda.stream(torch.cuda.Stream()):
    check_training(128, replay=True)
print("Transformer kernels passed", device)
