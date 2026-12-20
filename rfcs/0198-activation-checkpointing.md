# RFC 0198 · Recompute transformer layers during backward

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Model dimensions](0180-transformer-dimensions.md), [micro batches](0182-gradient-accumulation.md), [training state](0171-training-state.md)

## Problem

When a model has many layers, the tensors retained from their forward
passes can occupy much of the available memory. Smaller micro batches
can help, but eventually even one row has to fit. Recomputing layer
intermediates during backward offers another way to trade time for
memory. This is independent of saving a training state to disk.

## Guide

With PyTorch on CPU, enable activation checkpointing for a four-layer
model and keep the command line setting on restart.

```sh
mkdir -p target/recompute
export GOO_DEVICE=cpu GOO_LAYERS=4 GOO_CONTEXT=32 GOO_WIDTH=64
export GOO_ACTIVATION_CHECKPOINTING=1 GOO_STEPS=3
GOO_SAVE_STATE=target/recompute/state.pt goo run workloads/byte_lm -t python
GOO_RESUME=target/recompute/state.pt goo run workloads/byte_lm -t native
```

An existing Python loop can call `byte_lm.set_activation_checkpointing(model, True)`
before its next forward pass. Set it to `False` to release the policy.
Do not change the model, its mode or the inputs between the forward
pass and its backward pass. A layer can execute twice, so avoid hooks
that change its behavior or accumulate external side effects.

`GOO_CUDA_GRAPH=1 GOO_ACTIVATION_CHECKPOINTING=1` is an error before
training. CUDA graph capture with recomputation needs its own tests.

## Rules

- Add `set_activation_checkpointing(model: PyObject, enabled: bool)`
  for the standard and kernel model variants. The policy belongs to
  that model only. New models and inference loads start with it off.
  Do not change the parameter list, state dictionary, weight sharing,
  model configuration or public input shapes.
- Apply the policy only in training mode with autograd enabled. Call
  PyTorch's non-reentrant `torch.utils.checkpoint.checkpoint` separately
  for each transformer layer, passing its hidden states and causal mask
  and preserving RNG state. Keep embeddings, the final normalization,
  output projection, loss, backward invocation, gradient clipping and
  optimizer updates outside the checkpointed region. Avoid capturing
  a mutable layer index in a function remembered for later execution.
- Preserve both loss layouts, autocast, micro batches, frozen embeddings,
  causal masking and Python exception propagation. No recomputation
  during evaluation or generation. Do not install a new optimizer or
  step it on a failed backward pass. A new training call clears partial
  gradients as usual.
- `GOO_ACTIVATION_CHECKPOINTING` accepts `0` or `1`. Default to `0`.
  Reject other values and simultaneous CUDA graph replay. Store the
  Boolean `activation_checkpointing` only for an enabled full training
  state. Require the same training setting on resume. Checkpoint
  inference ignores it. Older training states retain default behavior.
- The step profiler can run either policy. Keep model dimensions,
  corpus generation, optimizer, seed, warmup and update count equal for
  comparisons. Measure the retained tensor storage separately from peak
  process memory and per-update time.

## Alternatives and costs

Micro batches reduce the number of rows in each forward call.
Recomputation reduces intermediates retained from earlier layers.
Either or both can help. Recomputing the entire model would include
the output projection, which can be expensive for large vocabularies.
This design cannot reduce parameter, gradient or optimizer storage.
Saving fewer activations does not guarantee lower process peak memory.

## Compatibility

Affects the PyTorch workload on Python bytecode and hosted native Linux.
No language, kernel ABI or standalone Wasm behavior changes. Other
models and custom training loops remain under the caller's control.

## Verification

Compare exact CPU training state, outputs and gradients for both
policies over multiple updates, including FP32, BF16, a partial micro
batch, tied weights and the compiled kernels. Observe layer invocations
on backward, frozen first inputs, evaluation, no-grad operation and
failure paths. Verify cross-host restart, incompatible options and
freshly installed clients. Report memory and timing for the same model.

## Open questions

Selecting only some layers and graph replay require separate evidence.
Distributed state and cross-device RNG policies remain outside scope.

## Decision and evidence

Implemented the opt-in policy in [the trainer](../workloads/byte_lm/src/recompute.goo).
The [comparison tests](../tests/recompute.py) matched CPU FP32 and
BF16 gradients, parameters, optimizer and random state with and without
recomputation on both Python hosts. They exercised both variants,
shared weights, frozen inputs, dropout, uneven micro batches, errors,
evaluation and cross-host restarts. Installed clients passed as well.

For six layers the bytes saved by autograd fell from 40,453,124 to
5,260,292. In the [12-layer comparison](../workloads/byte_lm/README.md#measure-activation-memory-and-time)
native peak process memory fell from 1,088.6 to 839.1 MiB and
throughput from 999 to 834 tokens/s. This tradeoff justifies an
explicit option. CUDA performance and replay remain unverified.
