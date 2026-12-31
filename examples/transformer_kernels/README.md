# Transformer kernels in Goo

This package implements nine kernels in Goo. Start with [matrix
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

The raw `flash_fwd`, `flash_dq` and `flash_dkv` kernels default to
32 queries × 32 keys, 64 threads and one pipeline stage. Fix a
different query count with `flash_fwd::<64>(q, k, v, scale, causal)`.
The four parameters are queries, keys, threads and stages.

The [autograd function](src/autograd.goo) and [backward helper](src/flash_backward.goo)
choose the following fixed schedules on CUDA for FP16 or BF16 with
head dimension 32 and both sequence lengths divisible by 64.
Other calls use the defaults. Neither path profiles at launch.

| Pass | Queries × keys | Threads | Stages |
| --- | ---: | ---: | ---: |
| Forward and dQ | 64 × 64 | 128 | 2 |
| dK and dV | 32 × 64 | 128 | 1 |

dK and dV keep two accumulators live, so this grid streams fewer
queries per iteration. Each kernel holds only one score tile.

For an explicit search on CUDA, use `_` on the raw calls. Each search
includes the default. Forward and dQ also try 64 × 32, while dK/dV
also tries 32 × 64. Each caches its own selection.

```rust
let (out, lse) = flash_fwd::<_>(q, k, v, scale, causal);
let (dq, delta) = flash_dq::<_>(q, k, v, grad, out, lse, scale, causal);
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
| Dao-AILab [backward preprocessing](https://github.com/Dao-AILab/flash-attention/blob/main/flash_attn/flash_attn_triton.py) and [FlashAttention backward](https://github.com/Dao-AILab/flash-attention/blob/main/csrc/flash_attn/src/flash_bwd_kernel.h) | [`flash_dq` and `flash_dkv`](src/flash_backward.goo) | Reconstruct probabilities from log-sum-exp. Split the gradient into query and key grids to give each output tile one writer. |

Other public kernels worth comparing are DeepSeek-V3's
[activation quantization, weight dequantization and FP8 GEMM](https://github.com/deepseek-ai/DeepSeek-V3/blob/main/inference/kernel.py),
[FlashMLA](https://github.com/deepseek-ai/FlashMLA) and TileLang's
[BSHD attention](https://github.com/tile-ai/tilelang/blob/main/examples/flash_attention/example_mha_fwd_bshd.py).
Those operations and layouts are outside this package.

## Train a rotary decoder

Use [SwiGLU and grouped attention](../../workloads/rotary_lm/README.md#train-with-goo-kernels)
in one [Goo training step](../llama_step.goo). `SwiGLU.apply(gate, up)`
saves both projections, flattens the batch and sequence axes for the
backward grid and restores both gradient shapes. It accepts an expanded
incoming gradient, including the one supplied by `loss.sum()`. Like
`FlashAttention.apply` it supports first derivatives.

## Attention in a training step

The [Goo class](src/autograd.goo) subclasses `torch.autograd.Function`.
Its public helper calls `FlashAttention.apply`. From Goo, call it like
the [training example](src/main.goo) with tensors that require gradients.

```rust
use autograd::flash_attention;

let out = flash_attention(q, k, v, true);
out.backward(dy);
```

For direct control, call the forward kernel and the backward helper.

```rust
let (out, lse) = flash_fwd(q, k, v, scale, causal);
let (dq, dk, dv) = flash_bwd(q, k, v, out, lse, grad, scale, causal);
```

- Supply `q` and `grad` of shape `[batch, heads, m, dim]`
  and `k` and `v` of shape `[batch, kv_heads, n, dim]`. All dimensions
  are positive and `heads` must be divisible by `kv_heads`. The
  [grouped read](../../docs/tilelang.md#share-key-and-value-heads)
  supports equal head counts, grouped queries and one shared KV head.
  All four inputs share device and storage dtype.
  Their last dimension is contiguous. Earlier dimensions can have
  different positive strides. The usual scale is `1 / sqrt(dim)`.
- Query `i` can see key `j` when `causal` is false or
  `j <= i + n - m`. The mask aligns the last query with the last
  key. With `m > n` the first `m - n` causal queries see no keys.
  Their output and gradients are zero and their log-sum-exp is `-inf`.
- In causal mode, the forward and dQ loops [stop at the last key
  tile](../../docs/tilelang.md#bound-a-pipeline) visible to their query
  block. The dK/dV loop starts at the first query tile that can use its
  keys. At length 512 the 32 × 32 schedule visits 136 of 256 tile
  pairs per head. The wider grids visit 36 of 64 pairs in forward
  and dQ, and 72 of 128 in dK/dV. The diagonal still needs a mask.
- The [grid order](../../docs/tilelang.md#map-the-longest-blocks-first)
  gives the earliest blocks the longest prefixes in forward and dQ.
  The earliest keys already have the longest suffix in dK/dV.
- Each query block updates a running maximum, sum and weighted output.
  Softmax uses base-two exponentials and FP32 accumulation. The saved
  log-sum-exp uses natural logarithms.
- The output retains the logical shape of the query. Its
  [storage order](../../docs/tilelang.md#choose-an-output-storage-order)
  is `[batch, m, heads, dim]`. Merging heads with
  `out.transpose(1, 2).flatten(2)` gives the projection a contiguous
  view without copying the output.
- `flash_bwd` launches two kernels. `flash_dq` first uses its accumulator
  to compute `delta = sum(out * grad, dim=-1)`, clears it and accumulates
  dQ over keys. It returns `(dq, delta)`. `flash_dkv` reads the same
  dot products and accumulates dK and dV over queries. Recomputing
  probabilities gives each gradient tile a single writer without
  storing a full attention matrix. For grouped queries the raw
  `flash_dkv` result has one contribution per query head. `flash_bwd`
  and `FlashAttention.apply` sum these partials over each group and
  return gradients matching the original compact K and V tensors. This
  needs temporary gradient storage proportional to the query head count.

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
contiguous copy for a broadcast gradient or a non-unit last stride.
To compare `loss.backward()` with PyTorch's scaled dot product attention,
run

```sh
goo build examples/transformer_kernels
PYTHONPATH=examples/transformer_kernels/build "$GOO_PYTHON" examples/transformer_kernels/autograd_example.py
```

Use `goo build examples/transformer_kernels -t pyi` for type hints
or `goo wheel examples/transformer_kernels` to package the Goo module.
Both builds include `FlashAttention` and `flash_attention`.

## Byte LM measurements

On one GeForce RTX 3080 Ti, Goo trained [Byte LM](../../workloads/byte_lm/README.md#train-with-a-goo-attention-kernel)
faster than PyTorch's flash SDPA at all three lengths with CUDA graph
replay. In eager mode Goo led only at 8192 tokens. These results apply
to causal BF16 attention with four heads of width 32. Both implementations
use the same PyTorch model, projections, loss and optimizer.

### Training throughput

Each cell gives the median in thousands of tokens per second, with
the range across six processes in parentheses. The percentage compares
the Goo median to SDPA. We rebuilt the [previous Goo kernels](https://github.com/clouds56-hello/goolang/tree/78f5a67/examples/transformer_kernels)
at `78f5a67` for this comparison. All three implementations used the
same execution mode in each row.

| Mode | Batch × length | Previous Goo | Goo | PyTorch SDPA | Goo vs SDPA |
| --- | --- | ---: | ---: | ---: | ---: |
| CUDA graph | 4 × 512 | 1206.7 (1076.9–1217.5) | 1330.4 (1323.7–1342.3) | 1269.5 (1161.0–1279.8) | +4.8% |
| CUDA graph | 1 × 2048 | 811.2 (806.5–817.3) | 1031.0 (1024.8–1038.5) | 960.1 (954.1–967.0) | +7.4% |
| CUDA graph | 1 × 8192 | 748.6 (739.4–753.6) | 1035.6 (1028.9–1046.6) | 1015.8 (1003.2–1021.7) | +1.9% |
| Eager | 4 × 512 | 377.7 (371.6–383.1) | 386.9 (373.7–392.0) | 470.0 (443.1–475.4) | −17.7% |
| Eager | 1 × 2048 | 380.2 (365.8–381.4) | 389.3 (367.2–390.8) | 475.8 (468.1–477.9) | −18.2% |
| Eager | 1 × 8192 | 741.7 (716.1–745.6) | 1023.6 (1011.1–1029.5) | 998.7 (982.1–1003.9) | +2.5% |

At 8192 tokens, the changes raised eager throughput by 38.0% over the
previous Goo kernels. Packing the output for the projection reduced
peak allocated tensor memory from 169.14 to 161.14 MiB. The eager peaks
now match SDPA at 48.11, 50.37 and 161.14 MiB in increasing length order.

The table excludes compilation. In separate fresh processes at 4 × 512,
the first eager update took 15.01 s with an empty TileLang cache and
0.35 s with SDPA. Model and optimizer construction preceded the timer.
For a short run, that startup cost can dominate.

### Where the time goes

These are eager times in microseconds for a single attention layer
with packed inputs. Forward, backward and the complete pair have
separate medians. CUDA events include gaps between kernel launches.

| Batch × length | Implementation | Forward | Backward | Pair |
| --- | --- | ---: | ---: | ---: |
| 4 × 512 | Goo | 96.6 | 221.2 | 318.3 |
| 4 × 512 | PyTorch SDPA | 40.4 | 97.1 | 137.1 |
| 1 × 2048 | Goo | 96.3 | 226.5 | 323.6 |
| 1 × 2048 | PyTorch SDPA | 56.5 | 117.8 | 174.6 |
| 1 × 8192 | Previous Goo | 490.3 | 1528.8 | 2018.6 |
| 1 × 8192 | Goo | 323.6 | 940.8 | 1263.6 |
| 1 × 8192 | PyTorch SDPA | 444.0 | 831.5 | 1275.4 |

At 8192 tokens the Goo forward pass took 27% less time than SDPA.
Backward still took 13% longer. The ranges for the complete layer
overlap. At shorter lengths the host spends much of the step
validating tensors and launching kernels. Replaying the full update
removes that repeated work. A captured graph requires stable tensor
shapes and storage.

### Eager calls through PyO3

The [optional launch helper](../../docs/tilelang.md#optional-cuda-launch-helper)
reuses the same verified specializations as the Goo adapter. We measured
wall time on the RTX 3080 Ti with BF16 inputs, CPython 3.14, PyTorch 2.15.0
and TileLang 0.1.16. Each cell is the median in microseconds over 16
batches of 384 warm calls. We rotated the order, pinned the calling
thread, and synchronized before and after each batch.

| Operation | Goo at `8a0a181` | Same new bytecode without helper | With helper | PyTorch |
| --- | ---: | ---: | ---: | ---: |
| RMSNorm, 2048 × 128 | 27.7 | 28.8 | 23.7 | 7.4 |
| SwiGLU, 2048 × 128 | 38.5 | 37.5 | 31.0 | 13.5 |
| Causal attention forward | 95.3 | 94.9 | 83.9 | 21.4 |
| Causal forward and gradients | 292.6 | 293.6 | 262.5 | 105.2 |

Attention used four sequences of 512 tokens with four heads of width 32
and views of one packed QKV allocation. PyTorch used `rms_norm`,
`silu(gate) * up` and SDPA. The helper saved about 11% on the combined
attention call. In six paired 64-update Byte LM runs at 4 × 512, the
median step fell from 8.08 to 7.76 ms, with overlapping ranges. At
1 × 2048 and 1 × 8192 the median difference was below 1%. The shared
host was busy. These results establish a reduction in launch overhead
but leave the end-to-end gain uncertain.

### Numerical agreement

We checked the output, natural log-sum-exp and gradients against an
independent FP32 causal softmax and matrix products, in chunks of 256
queries. The largest relative L2 differences across the three lengths
were 0.207% for output, 0.255% for dQ, 0.248% for dK and 0.230% for dV.
The maximum absolute log-sum-exp difference was below `1e-6`.

For training, start two models with identical weights and use the
same batches for Goo and SDPA. The table gives the largest differences
across three eager updates or three graph replays after three warm-ups
at each length. The last four columns are relative L2 differences over
all parameters. Both AdamW step counters advanced on every update.

| Mode | Absolute loss difference | Gradients | Weights | First moment | Second moment |
| --- | ---: | ---: | ---: | ---: | ---: |
| Eager | 0.0001984 | 0.464% | 0.0230% | 0.433% | 0.511% |
| CUDA graph | 0.0002594 | 0.483% | 0.0301% | 0.440% | 0.415% |

### How to repeat the comparison

Use [the full CUDA update example](../../workloads/byte_lm/README.md#replay-a-full-cuda-update)
with each batch and length above. We used CPython 3.14.10, PyTorch
2.15.0, TileLang 0.1.16 and one host thread pinned to CPU 6 on a
Ryzen 9 5900X. SDPA selected `ScaledDotProductFlashAttentionBackward0`
for every measured input shape.

- Reset `torch.manual_seed(831)` for each model. Use four transformer
  layers, width 128, four heads, feed-forward width 256, vocabulary
  256, flat loss, FP32 parameters, BF16 autocast and AdamW at 0.001.
- Generate a fresh GPU batch of random byte IDs per update. Warm up
  three times. For eager execution use ordinary AdamW and call `update()`
  directly. For CUDA graphs use `capturable=True` and capture the entire
  update including random inputs. Synchronize immediately before and
  after 64 updates or replays. Reset peak memory counters after warm-up
  for eager runs. Include the model and optimizer in the measurement.
- Run all three implementations in each process, once in each of the
  six possible orders per mode. For the layer comparison use BF16
  packed QKV views, a transposed output gradient and `torch.autograd.grad`.
  Record 128 event pairs after 12 warm-ups per run.
- See the [earlier class and launcher comparisons](https://github.com/clouds56-hello/goolang/blob/78f5a67/examples/transformer_kernels/README.md#byte-lm-measurements)
  for the cost of defining the autograd class in Goo.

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
Each attention grid places heads on x, batches on y and sequence
blocks on z. CUDA permits up to 65,535 batches and 65,535 blocks on
the sequence axis per launch. The attention examples omit dropout,
padding masks per batch, grouped-query attention and KV caching.

The [integration tests](../../tests/fixtures/check_transformer_kernels.py)
use independent tensor expressions, test a maximum change between
key tiles, exercise partial tiles, pitched and unaligned views, and
check which tensors autograd saves. They also train Byte LM for three
AdamW steps, including one with activation checkpointing. The CUDA
case also replays three updates with fresh IDs and compares the loss,
gradients, parameters and optimizer state against eager SDPA. See the
[compiler checks](../../docs/compiler.md#check-the-tilelang-backend)
for the CPU and CUDA commands.
