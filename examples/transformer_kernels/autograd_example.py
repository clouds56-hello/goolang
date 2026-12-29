"""Connect the Goo kernels to one PyTorch autograd node."""
import math
import os

import torch
from torch.autograd.function import once_differentiable
from torch.nn.functional import scaled_dot_product_attention

import transformer_kernels as kernels


class FlashAttention(torch.autograd.Function):
  @staticmethod
  def forward(ctx, q, k, v, causal):
    ctx.scale = 1.0 / math.sqrt(q.shape[-1])
    ctx.causal = causal
    out, lse = kernels.flash_fwd(q, k, v, ctx.scale, causal)
    ctx.save_for_backward(q, k, v, out, lse)
    return out

  @staticmethod
  @once_differentiable
  def backward(ctx, grad):
    # A scalar loss can supply an expanded gradient with zero strides.
    if grad.stride(-1) != 1 or 0 in grad.stride():
      grad = grad.contiguous()
    dq, dk, dv = kernels.flash_bwd(
      *ctx.saved_tensors, grad, ctx.scale, ctx.causal
    )
    return dq, dk, dv, None


def main():
  torch.manual_seed(17)
  device = os.environ.get("GOO_DEVICE", "cuda" if torch.cuda.is_available() else "cpu")
  dtype = torch.float16 if device == "cuda" else torch.float32
  # A single linear projection produces [batch, sequence, 3, heads, dim].
  packed = torch.randn(1, 47, 3, 2, 32, device=device, dtype=dtype, requires_grad=True)
  q, k, v = packed.permute(2, 0, 3, 1, 4).unbind(0)
  actual = FlashAttention.apply(q, k, v, True)
  actual.float().square().sum().backward()
  reference = scaled_dot_product_attention(q.float(), k.float(), v.float(), is_causal=True)
  target, = torch.autograd.grad(reference.square().sum(), packed)
  torch.testing.assert_close(actual.float(), reference, atol=0.002, rtol=0.01)
  torch.testing.assert_close(packed.grad, target, atol=0.01, rtol=0.02)
  print(f"Goo FlashAttention matched PyTorch through loss.backward() on {device}")


if __name__ == "__main__":
  main()
