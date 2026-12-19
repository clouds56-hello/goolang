# RFC 0175 · Contiguous rows for token loss

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Training state](0171-training-state.md), [held-out loss](0172-held-out-evaluation.md), [token IDs](0174-packed-token-ids.md)

## Problem

A vocabulary of 32,768 entries makes the scores of a full batch in
our training workload 32 MiB in FP32. A profile of three complete
CPU updates found two large copies between the final projection and
its backward pass. Their input shapes were `[16, 32768, 16]` and
`[16, 16, 32768]`. They took about 22% of the recorded CPU operator
time with AdamW. The model already produces consecutive scores for
a token. Passing the loss a separate row for each token could avoid
the copies.

## Guide

Train for one pass over the [packed input example](0174-packed-token-ids.md).

```sh
goo run workloads/token_ids -t wasm -- tokens.bin
GOO_CORPUS=tokens.bin GOO_CORPUS_FORMAT=u16le GOO_VOCAB_SIZE=512 GOO_SAMPLER=stream GOO_LOSS_LAYOUT=flat GOO_STEPS=3 goo run workloads/byte_lm -t python
```

From Python, import the [compiled model](../workloads/byte_lm/README.md#evaluate-held-out-text)
and select the layout before the first forward pass.

```python
import torch
import byte_lm

model = byte_lm.create_token_model("cpu", 512)
byte_lm.set_loss_layout(model, "flat")
ids = torch.arange(34).reshape(2, 17)
loss = byte_lm.loss_for(model, ids[:, :-1], ids[:, 1:])
assert loss.ndim == 0 and loss.isfinite()
loss.backward()
```

`GOO_LOSS_LAYOUT=fast` is invalid. Use `flat` or the existing
`sequence` calculation. The choice applies to the fixed probe and
training. The validation report keeps its independent per-token
calculation.

## Rules

- Use `sequence` by default. For logits with shape `[B, T, V]` the
  current calculation passes scores with shape `[B, V, T]` and
  labels with shape `[B, T]` to
  [cross entropy](https://docs.pytorch.org/docs/main/generated/torch.nn.functional.cross_entropy.html).
  The alternative presents the same scores as `[B * T, V]` and labels
  as `[B * T]`. Keep the token order, class dimension, mean reduction,
  gradient graph, ignore index and autocast behavior.
- Use [flatten](https://docs.pytorch.org/docs/stable/generated/torch.flatten)
  on just the batch and time axes. A contiguous projection needs only
  a view. The shifted labels can have row strides larger than their
  width and may need a small copy. Keep the shape check before combining
  axes. An accidental `[T, B]` target with the same number of elements
  must fail if `T != B`.
- Expose `set_loss_layout(model, layout)`. Attach the choice to that
  model alone. Keep the public scores in `[B, T, V]` order and keep
  the same set of parameters, buffers and state dictionary keys.
  The setting applies to both model variants and optimizers. Use
  the same layout during CUDA graph capture and replay.
- Store the new selection in full training checkpoints. Omission means
  `sequence` so older states remain usable. A layout mismatch must
  fail before any update. Reapply the setting to new Python models
  when continuing from weights alone.
- Provide a reproducible operator profile and matched whole-step
  benchmark. Record the model size, dtype, host, device, warmup, step
  count, examples per batch, peak memory and throughput. Keep profiling
  overhead outside throughput measurements. Report CUDA execution only
  when actually run on a CUDA device.

## Alternatives and costs

Changing every caller to the flat layout would leave one path. A
comparison of identical logits on CPU showed small rounding differences
in gradients and in BF16 losses. They can accumulate in optimizer
state. An explicit layout preserves the existing training trajectory
for resumed and baseline runs. It costs a branch and a setting.
Chunked projection and fused kernels can reduce additional memory
traffic, with more work on the backward pass and dtype handling.

## Compatibility

Keep all existing calls, saved weights and checkpoint settings valid.
This workload requires a Python host with PyTorch. Bytecode and
native Linux use the same calculations. The compiler, Wasm target
and portable dataset package are unchanged.

## Verification

Check the guide, wrong layouts and shapes, noncontiguous labels,
short sequences and partial batches. Compare both layouts with
independent PyTorch losses, gradients and optimizer steps in FP32
and BF16 on both models. Verify matching and mismatched restarts.
Measure at small and large vocabularies. Compare profiles for large
copies, and report timing and memory even when a result regresses.
Run the CPU tests, check device code generation and exercise GPU
training on a machine with an NVIDIA driver when available.

## Open questions

A different default requires evidence across devices and a restart
migration policy. Fusing loss with projection is separate work.

## Decision and evidence

Implemented as an opt-in layout. [The reference tests](../tests/loss_layout.py)
verified shared logit storage, shifted targets, model isolation and
16 comparisons of losses, gradients, optimizer state and updated
parameters on full and partial CPU batches. The [restart suite](../tests/resume.py)
passed 14 scenarios. A default-layout packed checkpoint also crossed
the old and new builds in both directions with identical saved values.

The [Goo profiler](../workloads/step_profile/src/main.goo) found both
large three-dimensional copies among the top CPU operators in
`sequence`. With `flat` neither was in the top 20. In [40 timed runs](../workloads/byte_lm/README.md#measure-throughput-and-peak-memory)
the 32,768-entry model improved from 825 to 1,278 tokens/s on bytecode
and 881 to 1,283 on native Linux. Peak RSS changed by less than 1 MiB.
The 256-entry ranges overlapped. Retaining the original default also
preserves the previous rounding behavior. A [CUDA replay check](../tests/replay.py)
covers both layouts. This machine had no available CUDA device.
