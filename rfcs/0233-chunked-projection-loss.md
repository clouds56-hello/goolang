# RFC 0233 · Chunked output projection and loss

**Status** Implemented
**Opened** 2026-12-20
**Related work** [causal epochs](0218-python-training-epoch.md), [rotary decoder](0220-rotary-decoder.md), [trainer](0222-rotary-training-command.md), [compact attention](0229-compact-rotary-attention.md)

## Problem

A sequence of 2,048 positions over 65,536 tokens produces 512 MiB
of FP32 scores before cross-entropy workspaces and gradients. With
a small decoder, this single activation can dominate training
memory. Splitting a previously computed tensor or retaining all
of the chunk graphs until one final backward leaves that problem
largely intact.

## Guide

Build and install the [rotary decoder](../workloads/rotary_lm/README.md)
and [training loop](../workloads/causal_epoch/README.md) for the
same CPython environment.

```python
import torch
import causal_epoch
import rotary_lm

torch.manual_seed(42)
model = rotary_lm.make_decoder(32768, width=32, heads=4, layers=1, ff_width=64)
optimizer = torch.optim.AdamW(model.parameters(), lr=0.001)
ids = torch.randint(32768, (2, 130))
rows = [{"input_ids": ids, "attention_mask": torch.ones_like(ids)}]
trained = causal_epoch.train_epoch(model, optimizer, rows, loss_chunk_size=64)
checked = causal_epoch.evaluate(model, rows, loss_chunk_size=64)
assert trained["tokens"] == checked["tokens"] == 258
assert trained["updates"] == 1 and model.training
with torch.no_grad():
  assert model(**rows[0]).shape == (2, 130, 32768)
```

For [command-line training](../workloads/rotary_train/README.md),
set `GOO_LOSS_CHUNK_SIZE=64` for both training and evaluation.
Choose a smaller value if temporary scores exhaust the available
memory. A negative value is invalid. Omit the setting or pass zero
for dense logits.

## Rules

- Append `loss_chunk_size` to `train_epoch`, `Progress.advance` and
  `evaluate`. Its unit is a shifted token position, including
  ignored positions. The default of zero keeps the ordinary
  `model(**inputs)` path and full batch score observers unchanged.
  Reject a nonzero size together with `on_batch`. A full score
  observer would require retaining all the chunks.
- In chunked mode require callable `model.forward_hidden(**inputs)`
  and `model.project(hidden)`. Check these before consuming the
  loader. The first returns a dense floating tensor of shape
  `[rows, time, width]` on the input device. The second independently
  maps `[positions, width]` to `[positions, vocab]` on the same
  device, with the same nonempty vocabulary for all chunks of the
  batch. Validate both shapes and reject out-of-range labels.
  Preserve the existing rules for labels, masks, ignored targets
  and nonfinite loss.
- The rotary decoder supplies these two operations with its
  registered parameters. Keep its ordinary forward, parameter keys,
  padded outputs, compact attention, caching and generation API.
  The split path bypasses top-level forward hooks. Use it only
  when the model can separate hidden states and a deterministic
  position-wise head. Head hooks and gradient hooks can run once
  per chunk. Distributed synchronization and stateful or stochastic
  heads are outside this contract.
- Shift once, flatten in row order and apply the full projection
  and summed cross-entropy to at most `loss_chunk_size` positions
  at a time. Preserve FP64 scores and promote lower precision to
  FP32 for the loss. Accumulate additive statistics and count the
  whole loader item as one batch. There is no averaging by chunk
  size or by the number of chunks.
- During training detach each hidden slice and run backward for
  that chunk immediately. Accumulate parameter gradients normally.
  If the original features require gradients, put each slice's
  derivative in its corresponding position, then backpropagate
  through the original decoder once. Support a frozen decoder or
  head, including a tied output weight. Do not retain the score
  tensors or their graphs across the batch. Validation runs under
  no-grad and restores prior training modes.
- Retain accumulation across batches, one normalization by the
  scored token count, clipping, optimizer and scheduler order,
  callbacks and cleanup of pending gradients on failure. Keep
  BF16 autocast local to the model computation. A partial update
  must never publish a checkpoint.
- The trainer accepts `GOO_LOSS_CHUNK_SIZE` from 0 to 2,147,483,647.
  Record a positive size in the checkpoint training settings and
  reject changes at resume. Dense states keep their existing
  format. Generation needs only the model configuration and weights.

## Costs and alternatives

Temporary score storage scales with chunk size times vocabulary.
The hidden states and their derivatives still scale with sequence
length. Parameters, gradients and optimizer memory still scale
with vocabulary. A runtime can briefly keep additional temporaries
until collection. Measure the actual peak on each host.
Smaller matrix multiplications, extra launches and repeated head
gradients can be slower. Accumulation order and kernel selection
can change rounding, especially in mixed precision. A specialized
fused loss could reduce this overhead on a narrower set of devices.

## Verification

Compare with an independent dense PyTorch objective on bytecode
and native CPython. Include all gradients, updates, optimizer state,
partial groups, ignored labels, left and right padding, compact
attention, frozen and tied weights, failures and mixed precision.
Check checkpoint replay across hosts, unchanged generation and
installed wheels. Time complete steps and measure peak memory on
large vocabularies in isolated processes on CPU and available CUDA.

## Open questions

How large should a chunk be on a particular device, and when does
the dense path remain preferable?

## Decision and evidence

Implemented. The [chunk loop](../workloads/causal_epoch/src/chunked.goo)
runs one decoder pass, backpropagates the full vocabulary loss per
slice and relays only hidden gradients to the decoder. The example
passes an explicit attention mask, as required by the decoder.
The existing dense API and checkpoints keep their defaults.

The [independent clients](../tests/rotary_loss.py) cover split
projections, ignored transitions, tied and frozen weights, scheduler
order and cleanup on failure. The [rotary comparisons](../tests/rotary_decoder.py)
checked every trainable gradient, weight, AdamW state and validation
report against a row-by-row reference over three steps. Both rotary
layouts and both CPython hosts passed on CPU and CUDA. The worst
relative L2 gradient error for the chunked BF16 sample versus FP32
was below 0.009 on each device. FP32 and BF16 packed training with
chunks of five and compact attention resumed across hosts after
updates 1 and 5, matching every checkpoint field. All three rotary
integration tests and fresh bytecode and native wheel clients passed.

The [step profile](../workloads/loss_profile/README.md) records
CPU and GPU results for 65,536 vocabulary entries and 1,024
targets. With 64 positions per call, local CUDA peak allocations
fell by about 81% on bytecode and 87% on native Linux. Median step
times rose on the GPU. Keep the size opt-in and benchmark on the
target hardware.
