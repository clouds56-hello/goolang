# Transformer kernels in Goo

This package implements ten kernels in Goo. Start with [matrix
multiplication](src/matrix.goo), then follow the two products and
online softmax in [FlashAttention](src/flash.goo). The host passes
PyTorch tensors directly to compiled TileLang kernels.

## Run the checks

From the repository root, with [Goo on PATH](../../README.md#try-it),
[PyTorch and TileLang](../../docs/tilelang.md#try-it) in the same
environment and a C++ compiler available, run

```sh
export GOO_PYTHON="$(command -v python3)"
goo run examples/transformer_kernels
goo test examples/transformer_kernels
```

The [host](src/main.goo) uses half precision on CUDA when available
and single precision on CPU otherwise. Set `GOO_DEVICE=cpu` or
`GOO_DEVICE=cuda` to choose. The first run includes JIT compilation.
Expect two lines like these, in addition to possible compiler messages.

```text
Matrix products, addition, SwiGLU and Sinkhorn passed on cpu
FlashAttention forward and dQ, dK, dV matched PyTorch on cpu
```

### Select a matrix schedule

The [matrix product](src/matrix.goo) declares three defaults.
`matmul(x, w)` uses 32×64×32 tiles. `matmul::<64>(x, w)` fixes
64 rows and keeps the remaining defaults. Neither call profiles.
The host checks both results against PyTorch.

Use `matmul::<_>(x, w)` to compare both row sizes on CUDA and cache
the faster schedule. To make that choice automatic for ordinary calls,
declare `BM` without a default and list both tuples as shown in the
[tile size guide](../../docs/tilelang.md#automatic-sizes).

## What was ported

These are independent Goo implementations of selected operations.
The upstream links identify the algorithms and schedules. Running
this example requires no checkout of those projects.

| Upstream source | Goo implementation | Scope of the example |
| --- | --- | --- |
| TileLang [elementwise addition](https://github.com/tile-ai/tilelang/blob/main/examples/elementwise/example_elementwise_add.py) and [GEMM](https://github.com/tile-ai/tilelang/blob/main/examples/gemm/example_gemm.py) | [`add` and `matmul`](src/matrix.goo) | Two-dimensional grids. GEMM stages 32×32 or 64×32 left tiles and 32×64 right tiles through shared memory and accumulates in FP32. |
| DeepSeek [DeepGEMM dense NT interface](https://github.com/deepseek-ai/DeepGEMM/blob/main/csrc/apis/gemm.hpp) | [`gemm_nt`](src/deepseek.goo) | `x @ weight.T` with both inputs stored row-major. This covers the dense product without a separate transpose, grouped experts, quantization or an optional addend. |
| DeepSeek TileKernels [SwiGLU forward](https://github.com/deepseek-ai/TileKernels/blob/main/tile_kernels/quant/swiglu_forward_cuda.py) and [backward](https://github.com/deepseek-ai/TileKernels/blob/main/tile_kernels/quant/swiglu_backward_cuda.py) | [`swiglu` and `swiglu_bwd`](src/deepseek.goo) | Unquantized `silu(gate) * up` with separate inputs. Backward returns both derivatives in one launch. No routing or clipping. |
| DeepSeek TileKernels [mHC Sinkhorn](https://github.com/deepseek-ai/TileKernels/blob/main/tile_kernels/mhc/sinkhorn_cuda.py) | [`mhc_sinkhorn`](src/deepseek.goo) | One square matrix per token. Start with stable row softmax plus epsilon and column normalization. Repeat row and column normalization nine more times. |
| TileLang [BHSD attention](https://github.com/tile-ai/tilelang/blob/main/examples/flash_attention/example_mha_fwd_bhsd.py) and Dao-AILab [FlashAttention forward](https://github.com/Dao-AILab/flash-attention/blob/main/csrc/flash_attn/src/flash_fwd_kernel.h) | [`flash_fwd`](src/flash.goo) | Dense attention in 32×32 score tiles. Return the output and FP32 log-sum-exp. Supports causal masking and unequal sequence lengths. |
| Dao-AILab [backward preprocessing](https://github.com/Dao-AILab/flash-attention/blob/main/flash_attn/flash_attn_triton.py) and [FlashAttention backward](https://github.com/Dao-AILab/flash-attention/blob/main/csrc/flash_attn/src/flash_bwd_kernel.h) | [`flash_delta`](src/flash.goo), [`flash_dq` and `flash_dkv`](src/flash_backward.goo) | Reconstruct probabilities from log-sum-exp. Split the gradient into query and key grids to give each output tile one writer. |

Other public kernels worth comparing are DeepSeek-V3's
[activation quantization, weight dequantization and FP8 GEMM](https://github.com/deepseek-ai/DeepSeek-V3/blob/main/inference/kernel.py),
[FlashMLA](https://github.com/deepseek-ai/FlashMLA) and TileLang's
[BSHD attention](https://github.com/tile-ai/tilelang/blob/main/examples/flash_attention/example_mha_fwd_bshd.py).
Those operations and layouts are outside this package.

## Attention in a training step

```rust
let (out, lse) = flash_fwd(q, k, v, scale, causal);
let (dq, dk, dv) = flash_bwd(q, k, v, out, lse, grad, scale, causal);
```

- Supply `q` and `grad` of shape `[batch, heads, m, dim]`
  and `k` and `v` of shape `[batch, heads, n, dim]`. All dimensions
  are positive. All four inputs share device and storage dtype.
  Their last dimension is contiguous. Earlier dimensions can have
  different positive strides. The usual scale is `1 / sqrt(dim)`.
- Query `i` can see key `j` when `causal` is false or
  `j <= i + n - m`. The mask aligns the last query with the last
  key. With `m > n` the first `m - n` causal queries see no keys.
  Their output and gradients are zero and their log-sum-exp is `-inf`.
- As a block streams the keys, a new maximum rescales both the running
  sum and the weighted output. At the end the kernel divides by the
  sum and saves the maximum plus the natural log of the sum.
- `flash_bwd` is an ordinary Goo function. It computes
  `delta = sum(out * grad, dim=-1)`, then launches separate sweeps
  over keys for `dq` and queries for `dk` and `dv`. This recomputes
  scores to avoid atomics and a full attention matrix.

The [PyTorch sample](autograd_example.py) registers one first-order
autograd operation and saves `q`, `k`, `v`, `out` and `lse`. For
one packed projection in `[batch, sequence, 3, heads, dim]` order,
the following views share storage with the projection.

```python
q, k, v = packed.permute(2, 0, 3, 1, 4).unbind(0)
out = FlashAttention.apply(q, k, v, True)
```

Backward accepts a transposed head view of the gradient. The adapter
makes a contiguous copy for a broadcast gradient or a non-unit last
stride. To compare `loss.backward()` with PyTorch's scaled dot product
attention, run

```sh
goo build examples/transformer_kernels
PYTHONPATH=examples/transformer_kernels/build "$GOO_PYTHON" examples/transformer_kernels/autograd_example.py
```

Use `goo build examples/transformer_kernels -t pyi` for type hints
or `goo wheel examples/transformer_kernels` to package the Goo module.
The Python adapter stays in the example.

## Inspect a kernel

```sh
goo tile examples/transformer_kernels --kernel gemm_nt --dim m=33 --dim k=39 --dim n=51
goo tile examples/transformer_kernels --kernel mhc_sinkhorn --dim n=7 --emit tir
goo tile examples/transformer_kernels --kernel flash_fwd --dim m=47 --dim n=97 --dim dim=32 --flag causal --dtype float16 --emit tir
goo tile examples/transformer_kernels --kernel flash_dkv --device b200 --dtype bfloat16 --emit source
```

The first command needs only Goo. In the forward TIR, find the
four key iterations for 97 keys. Each iteration has two `T.gemm`
operations and two reductions. The temporary score matrix has
32×32 elements regardless of the sequence lengths.

## Limits and tests

Use FP32, FP16 or BF16 tensors. The Sinkhorn example targets small
FP32 matrices. CUDA can use TF32 for FP32 matrix inputs. Storage
rounding and reduction order also affect numerical agreement.
Available shared memory and register space limit the head width.
Only `matmul` lists tuning choices. The attention examples omit dropout,
padding masks per batch, grouped-query attention and KV caching.

The [integration tests](../../tests/fixtures/check_transformer_kernels.py)
use independent tensor expressions, test a maximum change between
key tiles, exercise partial tiles, pitched and unaligned views, and
check which tensors autograd saves. See the
[compiler checks](../../docs/compiler.md#check-the-tilelang-backend)
for the CPU and CUDA commands.
