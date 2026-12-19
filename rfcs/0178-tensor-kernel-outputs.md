# RFC 0178 · Reuse PyTorch tensors for kernel outputs

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Numerical kernels](0145-numerical-kernels.md), [Python buffers](0169-python-kernel-buffers.md), [checked tensors](0170-checked-tensors.md)

## Problem

The clipped SGD optimizer already performs clipping, scaling and
subtraction in one Goo kernel. It then copies the result back into each
weight. A CPU profile of the default transformer with 32,768 vocabulary
entries showed 18 separate temporary outputs totalling 8,556,160 bytes
per step, followed by 18 copies into the parameters. Each output
only needs the previous values at the same index.

## Guide

Build the [training kernels](../workloads/train_ops/src/updates.goo)
for the current Python environment.

```sh
goo build workloads/train_ops -t extension
export PYTHONPATH="$PWD/workloads/train_ops/build"
```

```python
import torch
import train_ops

p = torch.nn.Parameter(torch.tensor([1.0, 2.0, 3.0]))
p.grad = torch.tensor([2.0, 0.5, -4.0])
weight = p.detach()
result = train_ops.clipped_step(weight, p.grad, 0.25, out=weight)
assert result is weight
torch.testing.assert_close(p, torch.tensor([0.75, 1.875, 3.25]))
```

The Goo spelling is
`kernels.clipped_step(weight, p.grad, rate, out: weight)`. Keep the
detached tensor in a local variable. The individual parameter keeps
its identity, and another reference to it sees the new values.
Finish backpropagation before updating parameters.

The call `train_ops.clip_gradient(weight[:-1], out=weight[1:])` fails.
The two slices overlap, so writing one element could change a later
input. Use the same tensor object for an elementwise update or choose
a disjoint destination.

## Rules

- Allow a native extension kernel to accept an ordinary dense
  `torch.Tensor` destination through the existing `out` keyword.
  Require all inputs positionally, at least one input tensor and
  exactly one keyword. Scalars keep their existing broadcast rules.
  Keep the [buffer protocol rules](0169-python-kernel-buffers.md) for
  Python buffer destinations. A call cannot mix the two storage APIs.
- Validate devices, storage, shape, dense contiguous layout and
  alignment before writing. Match the exact dtype and shape of the
  existing allocating operation, including zero dimensions and
  [row reductions](../docs/kernels.md#sum-over-the-last-dimension).
  Return the same output object. A supplied output is never resized.
- `out` is a forward-only call. Reject tensors requiring gradients,
  forward-mode [dual tensors](https://docs.pytorch.org/docs/stable/generated/torch.autograd.forward_ad.unpack_dual.html)
  with active tangents, and inference tensor destinations that lack a
  version counter. This includes explicitly requested outputs on a
  `grad` kernel. Omit `out` for autograd. Keep saved tensors and
  parameter [detach semantics](https://docs.pytorch.org/docs/stable/generated/torch.Tensor.detach.html)
  under the host's control.
- For elementwise operations, the output may be the same Python tensor
  object as one or several inputs. Read every operand for one element
  before writing that element. Otherwise require disjoint byte spans.
  Even equal addresses from separate objects can have independent
  version counters. A reduction always requires disjoint spans. Ignore
  empty spans. No other operation may concurrently read a destination
  or modify participating storage. Use writable tensors whose backing
  memory follows PyTorch's alias and version rules.
- Add `train_clipped_fused(model, kernels, inputs, targets, rate, bf16)`
  to the training workload. It updates each detached weight through
  `out` after backward. The trainer selects this path for
  `GOO_OPTIMIZER=clipped_sgd`. Keep `train_clipped` and
  `train_clipped_sgd` as positional clients for an older kernel or a
  user-supplied implementation. AdamW remains the default optimizer.
- Keep DLPack exports alive for the call, including on error. Reuse
  an input export for an identical destination. After all checks and
  before mutation, advance the output's version once through
  [`torch.autograd.graph.increment_version`](https://docs.pytorch.org/docs/stable/generated/torch.autograd.graph.increment_version.html),
  including for an empty result. A failed validation leaves the storage
  and version alone. Device execution failures after dispatch can
  leave a version increment or a partial write.
- CUDA uses the selected current stream, including
  [storage lifetime tracking](https://docs.pytorch.org/docs/stable/generated/torch.Tensor.record_stream.html).
  The caller must order work on different streams. Keep the same
  kernel arguments and launch count. Eliminate disjointness assumptions
  in the generated elementwise code where exact reuse is supported.
  Public C and PTX callers keep their existing contracts.

## Alternatives and costs

Copying into each parameter after allocating its replacement already
works and keeps automatic version tracking. PyTorch also supports
in-place scaled addition after computing a clipped gradient. Both
approaches need another tensor. Explicit destinations can avoid that
allocation and copy at the cost of checking aliases and the host's
autograd metadata. These checks can dominate small operations. Timing
both an isolated update and a complete step is important.

## Compatibility

The new calls use existing keyword syntax at the Python boundary.
Ordinary tensor calls still allocate fresh results, and differentiable
calls still create their original backward graphs. Keep Wasm, bytecode
and scalar kernels unchanged. Rebuild a kernel extension before a
client uses its new output mode. In particular rebuild `train_ops`
along with the trainer when using clipped SGD. The same optimizer
parameters and checkpoint format work with both implementations.

## Verification

Compare exact storage, shapes, identity and results against PyTorch
on all four floating formats. Exercise sums, empty and scalar tensors,
storage offsets, repeated inputs, partial overlaps in each direction,
distinct aliases, invalid dtypes and devices, gradient checks and
lifetime after errors. Test mutation through a detached view against
a graph that saved its parameter. Compare several training steps and
checkpoints. Verify CPU execution and emitted PTX independently. Run
CUDA stream and replay checks where hardware is available. Measure
allocation traffic and repeated timings on the same data and model.

## Open questions

General strided outputs, work on multiple devices and automatic
differentiation through an in-place call each need separate designs.

## Decision and evidence

Adopt the explicit destination for forward calls. The
[extension](../src/native/kernels/tensors.c) checks tensor storage,
aliasing and autograd metadata before dispatch. The [trainer](../workloads/byte_lm/src/updates.goo)
uses the new path for clipped SGD and keeps the older Python entry
points for clients that only accept positional arguments.

[Destination tests](../tests/kernel_outputs.py) checked all four
storage types, reductions, overlap in both directions, DLPack lifetime,
errors, version updates and stale saved gradients. Both the bytecode and
native clients passed [five-step comparisons](../tests/kernels.py) for
both model variants in FP32 and BF16. The installed trainer reproduced
all 17 weights of the kernel model after a restart.

The [CPU comparison](../workloads/byte_lm/README.md#compare-clipped-sgd-updates)
verified exact final values in 80 fresh processes. Reuse eliminated
18 temporary tensors and copies per default-model update. It helped
the large weight update. PyTorch's in-place addition won on the small
tensor and byte model. Whole-step timing ranges overlapped at a
vocabulary of 32,768. This supports explicit reuse where allocation
matters. It gives no general training speed guarantee.

PTX generation and CPU execution through CUDA-enabled builds passed.
CUDA device execution, profiling and [graph replay](../tests/replay.py)
still need a compatible GPU. Host mutation bookkeeping runs at graph
capture time and does not run again on each device replay.
