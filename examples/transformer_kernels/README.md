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

### Select an attention schedule

The default `flash_fwd`, `flash_dq` and `flash_dkv` calls use 32 queries
by 32 keys. `flash_delta` reduces 16 rows at a time. These calls run
without a search, including when called through the autograd example.
To fix a different query count, write `flash_fwd::<64>(q, k, v, scale, causal)`.

For an explicit search, substitute these calls for the default launches
in Goo. Each search includes the default. On CUDA, forward and dQ also
try 64×32, while dK/dV also tries 32×64. Each caches its own selection.

```rust
let (out, lse) = flash_fwd::<_>(q, k, v, scale, causal);
let delta = flash_delta(out, grad);
let dq = flash_dq::<_>(q, k, v, grad, lse, delta, scale, causal);
let (dk, dv) = flash_dkv::<32, _>(q, k, v, grad, lse, delta, scale, causal);
```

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
| TileLang [BHSD attention](https://github.com/tile-ai/tilelang/blob/main/examples/flash_attention/example_mha_fwd_bhsd.py) and Dao-AILab [FlashAttention forward](https://github.com/Dao-AILab/flash-attention/blob/main/csrc/flash_attn/src/flash_fwd_kernel.h) | [`flash_fwd`](src/flash.goo) | Dense attention with 32×32 score tiles by default. Return the output and FP32 log-sum-exp. Supports causal masking and unequal sequence lengths. |
| Dao-AILab [backward preprocessing](https://github.com/Dao-AILab/flash-attention/blob/main/flash_attn/flash_attn_triton.py) and [FlashAttention backward](https://github.com/Dao-AILab/flash-attention/blob/main/csrc/flash_attn/src/flash_bwd_kernel.h) | [`flash_delta`](src/flash.goo), [`flash_dq` and `flash_dkv`](src/flash_backward.goo) | Reconstruct probabilities from log-sum-exp. Split the gradient into query and key grids to give each output tile one writer. |

Other public kernels worth comparing are DeepSeek-V3's
[activation quantization, weight dequantization and FP8 GEMM](https://github.com/deepseek-ai/DeepSeek-V3/blob/main/inference/kernel.py),
[FlashMLA](https://github.com/deepseek-ai/FlashMLA) and TileLang's
[BSHD attention](https://github.com/tile-ai/tilelang/blob/main/examples/flash_attention/example_mha_fwd_bshd.py).
Those operations and layouts are outside this package.

## Attention in a training step

The [Goo class](src/autograd.goo) subclasses `torch.autograd.Function`.
Its public helper calls `FlashAttention.apply`. From Goo, call it like
the [training example](src/main.goo) with tensors that require gradients.

```rust
use autograd::flash_attention;

let out = flash_attention(q, k, v, true);
out.backward(dy);
```

Inside the class, the forward and backward methods invoke the raw kernels.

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
- In causal mode, the forward and dQ loops [stop at the last key
  tile](../../docs/tilelang.md#bound-a-pipeline) visible to their query
  block. The dK/dV loop starts at the first query tile that can use its
  keys. At length 512, each pass visits 136 of 256 tile pairs per head.
  The diagonal tile still needs its element mask.
- As a block streams the keys, a new maximum rescales both the running
  sum and the weighted output. At the end the kernel divides by the
  sum and saves the maximum plus the natural log of the sum.
- `flash_bwd` is an ordinary Goo function. It computes
  `delta = sum(out * grad, dim=-1)`, then launches separate sweeps
  over keys for `dq` and queries for `dk` and `dv`. This recomputes
  scores to avoid atomics and a full attention matrix.

`forward` calls `ctx.save_for_backward(q, k, v, out, lse)`. The context
also holds the scale and causal flag. `backward` returns the three
gradients and `None` for the flag. The imported `#[once_differentiable]`
decorator limits this operation to first derivatives.

A [Python caller](autograd_example.py) imports the same class. For one
packed projection in `[batch, sequence, 3, heads, dim]` order, the following
views share storage with the projection.

```python
from transformer_kernels import FlashAttention

q, k, v = packed.permute(2, 0, 3, 1, 4).unbind(0)
out = FlashAttention.apply(q, k, v, True)
out.float().square().sum().backward()
```

Backward accepts a transposed head view of the gradient. It makes a
contiguous copy for a broadcast gradient or a non-unit last stride. To compare `loss.backward()` with PyTorch's scaled dot product
attention, run

```sh
goo build examples/transformer_kernels
PYTHONPATH=examples/transformer_kernels/build "$GOO_PYTHON" examples/transformer_kernels/autograd_example.py
```

Use `goo build examples/transformer_kernels -t pyi` for type hints
or `goo wheel examples/transformer_kernels` to package the Goo module.
Both builds include `FlashAttention` and `flash_attention`.

## Byte LM measurements

### Cost of defining the autograd class in Goo

We ran Byte LM on a GeForce RTX 3080 Ti with BF16 autocast, PyTorch
2.15.0, TileLang 0.1.16 and CPython 3.14.10. The
[previous Python class](https://github.com/clouds56-hello/goolang/blob/ec0148b/examples/transformer_kernels/autograd_example.py)
and the [Goo class](src/autograd.goo) both called the same kernels
in the same `.pyc` module. Pass each class’s `FlashAttention.apply` to
`lm.set_attention`. SDPA uses PyTorch's built-in attention.

Each cell gives the median training throughput in thousands of tokens
per second and the range across six processes. We used all six orders
of the three implementations, with the [training setup below](#how-to-repeat-the-comparison).

| Batch × length | Python class | Goo class | PyTorch SDPA |
| --- | ---: | ---: | ---: |
| 4 × 512 | 372 (351–383) | 377 (328–387) | 465 (434–470) |
| 1 × 2048 | 375 (250–388) | 360 (315–388) | 432 (420–481) |
| 1 × 8192 | 744 (736–746) | 744 (733–748) | 999 (997–1002) |

The two class implementations had overlapping ranges at every length.
At 8,192 tokens both peaked at 169.1 MiB of allocated tensor memory.
Median forward and backward times were 485 and 1,513 µs for the Python
class and 484 and 1,508 µs for Goo. In a separate six-process run using
the public `flash_attention` helper, we measured 748k tokens/s at that
length, compared with 745k for the Python class and 1,000k for SDPA.

With identical packed inputs and incoming gradients, both Goo entry
points matched the Python class exactly for the output, log-sum-exp
and all three input gradients at each length. The complete training
runs at 8,192 tokens varied between repetitions of the same backend,
including SDPA, despite the fixed seed. See the
[CUDA reproducibility checks](../../workloads/byte_lm/README.md#check-attention-on-cuda).

### Earlier kernel and launcher comparison

The following measurements used the Python autograd class.
Use [the same trainer](../../workloads/byte_lm/README.md#train-with-a-goo-attention-kernel)
for PyTorch SDPA and Goo FlashAttention. “Goo before” uses the kernels
and launcher from `14a8bba`. “Goo now” adds bounded loops, reuses checks
for identical input sizes and strides, and permits vectorized transfers
for aligned packed views. Both Goo versions use 32×32 tiles.

These local measurements used a GeForce RTX 3080 Ti with 12 GiB,
driver 620.70.06, CUDA 13.4, PyTorch 2.15.0, TileLang 0.1.16 and
CPython 3.14.10. Throughput covers the whole training step. The two
latency columns measure one attention layer in isolation. Each entry
is the median across six processes. The range gives the lowest and highest
training throughput in thousands of tokens per second.

| Batch × length | Precision | Attention | k tokens/s (range) | Forward µs | Backward µs | Peak MiB |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| 4 × 512 | BF16 | PyTorch SDPA | 428 (381–449) | 42 | 116 | 48.1 |
| 4 × 512 | BF16 | Goo before | 303 (266–343) | 136 | 418 | 50.1 |
| 4 × 512 | BF16 | Goo now | 341 (291–369) | 101 | 283 | 50.1 |
| 1 × 2048 | BF16 | PyTorch SDPA | 405 (303–436) | 57 | 118 | 50.4 |
| 1 × 2048 | BF16 | Goo before | 300 (253–317) | 138 | 445 | 52.4 |
| 1 × 2048 | BF16 | Goo now | 335 (262–353) | 72 | 308 | 52.4 |
| 1 × 8192 | BF16 | PyTorch SDPA | 969 (903–1002) | 443 | 831 | 161.1 |
| 1 × 8192 | BF16 | Goo before | 434 (425–445) | 1069 | 2892 | 169.1 |
| 1 × 8192 | BF16 | Goo now | 718 (686–736) | 494 | 1539 | 169.1 |
| 4 × 512 | FP32 | PyTorch SDPA | 520 (428–583) | 124 | 290 | 70.1 |
| 4 × 512 | FP32 | Goo before | 370 (303–398) | 136 | 408 | 74.1 |
| 4 × 512 | FP32 | Goo now | 400 (371–441) | 96 | 275 | 74.1 |
| 1 × 2048 | FP32 | PyTorch SDPA | 287 (282–292) | 374 | 926 | 72.4 |
| 1 × 2048 | FP32 | Goo before | 376 (332–398) | 130 | 417 | 76.4 |
| 1 × 2048 | FP32 | Goo now | 419 (409–455) | 106 | 349 | 76.4 |

At 8,192 tokens, Goo trained 65% faster than before and reached
74% of SDPA throughput in BF16. The attention sweeps visit
32,896 of 65,536 tile pairs per head. The backward pass still costs
1.85× as much time as SDPA. Peak tensor memory stayed at
169.1 MiB for Goo, 8.0 MiB above SDPA.

The Goo throughput ranges overlap at 512 and 2,048 tokens in BF16.
Short sequences are sensitive to host overhead. At 512 tokens, replaying
Goo’s forward and backward passes as separate CUDA graphs took
22 and 64 µs, compared with 101 and 283 µs for eager calls.
The table uses eager execution throughout.

PyTorch selected FlashAttention for BF16 and its memory-efficient
attention backend for FP32 on these packed views. The generated CUDA
used TF32 inputs for Goo’s FP32 matrix products. PyTorch’s matmul
TF32 flag was off. Keep that precision difference in mind when
comparing the FP32 rows.

### First step and numerical agreement

For one cold BF16 run at 4 × 512, the first optimizer step took
0.29 s with SDPA, 13.88 s with the previous kernels and
13.49 s with the new defaults. Of that last time, 11.59 s went
to four TileLang compile calls. Requesting all three searches took
24.76 s for the first step with seven compile calls (22.04 s).
Each process started with an empty TileLang kernel cache.
Model and optimizer construction preceded the timer.

The table shows the largest differences between the revised kernels
and PyTorch SDPA over the first three updates at each length. The last
four columns give relative L2 errors.

| Precision | Absolute loss difference | Gradients | Weights | First moment | Second moment |
| --- | ---: | ---: | ---: | ---: | ---: |
| BF16 | 0.000153 | 0.467% | 0.0232% | 0.438% | 0.522% |
| FP32 | 0.0000100 | 0.0546% | 0.00955% | 0.0470% | 0.0281% |

### How to repeat the comparison

- Set `torch.manual_seed(831)`. Use a four-layer transformer with
  width 128, four heads, feed-forward width 256, vocabulary 256 and
  context equal to the sequence length. Use the flat loss layout and
  AdamW at 0.001. BF16 means autocast with FP32 parameters.
- Draw a `[batch, length + 1]` tensor of random byte IDs on the GPU
  for each update. Shift the IDs by one to form the targets. After
  three warm-up steps, reset PyTorch’s peak memory counters and time
  64 `train_adamw` updates with synchronization at the boundaries.
  Peak memory is allocated tensor memory including the live model
  and optimizer. Rotate through the six orders of the three backends.
- For the separate layer timings, take Q, K and V views of one packed
  projection and supply a transposed gradient. Time the causal call
  and `torch.autograd.grad` with CUDA events. Use the median of 128
  pairs after 12 warm-ups. These timings include gaps between launches.
  For the graph comparison, capture forward and backward separately
  after warm-up. Time 64 groups of eight replays per pass.
- For agreement, restart from identical parameters and compare three
  updates on the same batches. Check the absolute loss difference and
  the L2 norm of each difference divided by the reference norm over
  all parameters. The [regression test](../../tests/fixtures/check_transformer_kernels.py)
  also checks a partial tile and activation checkpointing.

## Inspect a kernel

```sh
goo tile examples/transformer_kernels --kernel gemm_nt --dim m=33 --dim k=39 --dim n=51
goo tile examples/transformer_kernels --kernel mhc_sinkhorn --dim n=7 --emit tir
goo tile examples/transformer_kernels --kernel flash_fwd --dim m=47 --dim n=97 --dim dim=32 --flag causal --dtype float16 --emit tir
goo tile examples/transformer_kernels --kernel flash_dkv --device b200 --dtype bfloat16 --emit source
```

The first command needs only Goo. In the forward TIR, the first
32 queries visit three key tiles. The remaining 15 queries visit all
four. Each iteration has two `T.gemm` operations and two reductions.
The temporary score matrix stays at 32×32 elements.

## Limits and tests

Use FP32, FP16 or BF16 tensors. The Sinkhorn example targets small
FP32 matrices. CUDA can use TF32 for FP32 matrix inputs. Storage
rounding and reduction order also affect numerical agreement.
Available shared memory and register space limit the head width.
The attention examples omit dropout,
padding masks per batch, grouped-query attention and KV caching.

The [integration tests](../../tests/fixtures/check_transformer_kernels.py)
use independent tensor expressions, test a maximum change between
key tiles, exercise partial tiles, pitched and unaligned views, and
check which tensors autograd saves. They also train Byte LM for three
AdamW steps, including one with activation checkpointing. See the
[compiler checks](../../docs/compiler.md#check-the-tilelang-backend)
for the CPU and CUDA commands.
