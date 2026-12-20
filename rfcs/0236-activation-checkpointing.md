# RFC 0236 · Activation checkpointing for the rotary decoder

**Status** Implemented
**Opened** 2026-12-20
**Related work** [rotary decoder](0220-rotary-decoder.md), [chunked loss](0233-chunked-projection-loss.md), [grouped queries](0234-grouped-query-attention.md)

## Problem

Deeper decoders keep more intermediate tensors alive for backward.
Splitting the vocabulary projection into chunks reduces the size of
the logits. It leaves every block's attention and feed-forward
activations in memory. A user willing to do more computation should
be able to trade some of those activations for larger batches.

## Guide

From the repository root with PyTorch installed, train on the CPU.

```sh
GOO_CHECKPOINT_BLOCKS=1 GOO_LAYERS=4 GOO_EPOCHS=1 \
  target/release/goo run workloads/rotary_train -t python -- docs/targets.md docs/macros.md
```

Expect evaluations for epochs 0 and 1. Use `-t native` for Linux
native hosting. In Python, pass `checkpoint_blocks=True` to
`rotary_lm.make_decoder` and use the usual forward and backward
calls. A value of `2` for `GOO_CHECKPOINT_BLOCKS` is an error.
This option affects autograd. Saving the experiment to disk still
requires `GOO_SAVE_STATE`.

## Rules

- Append `checkpoint_blocks: bool = false` to `make_decoder`. Add
  `GOO_CHECKPOINT_BLOCKS` to the training command, accepting `0`
  (the default) and `1`. Preserve all existing calls, initialization
  order, parameter names, shapes and state dictionaries.
- When enabled with gradients and the block list in training mode,
  checkpoint each block through PyTorch's non-reentrant checkpoint
  operation. Use it for both the ordinary and hidden-state paths.
  Keep one block input, the shared rotary tables and mask, and the
  matching layer and head geometry available for replay. Do not
  retain a reference to the enclosing decoder or to all block
  outputs in a callback.
- Allow gradient calculation with frozen input embeddings and
  `torch.autograd.grad`. Preserve PyTorch's RNG handling for CPU
  and the input device, autocast state and exceptions. Checkpointed
  operations must behave consistently on replay. Side-effecting
  hooks can run twice or be skipped if replay stops early.
- Bypass checkpointing under `no_grad`, inference mode and
  `model.eval()`. Cached generation is unchanged. Store an enabled
  setting as `settings.checkpoint_blocks` in training snapshots.
  Resume requires the same setting. Omit it when disabled to keep
  old snapshots loadable. The architecture and generation options
  are independent of this training choice.
- Use the installed PyTorch implementation on both CPython hosts.
  The portable Wasm target and the Goo language remain unchanged.

## Costs and alternatives

Backward repeats part of the forward computation. The benefit
depends on depth, batch size, kernel selection and the relative
size of optimizer state and logits. Splitting each block into
smaller regions could tune the trade-off but requires a policy
for which operations to retain. Start with one region per block.
Offloading to host memory introduces a separate bandwidth cost.

## Verification

Compare outputs, all parameter gradients and RNG state with
checkpointing off and on. Count real replays, check fewer saved
tensor bytes, exercise frozen embeddings, exceptions, mixed
precision, grouped heads, compact masks and chunked projection.
Train through a cross-host restart, reject incompatible settings
and run generation from the result. Report synchronized timing and
peak device allocation on a multi-layer model with a fixed batch,
plus a CPU run. Keep the measurements separate from pass thresholds.

## Open questions

Which layers dominate memory for each training shape? Would
selective recomputation justify exposing a finer control?

## Decision and evidence

Implemented the opt-in non-reentrant path in the [decoder](../workloads/rotary_lm/src/decoder.goo).
The block callback captures one layer, its head geometry and shared
position data. The [replay tests](../tests/rotary_replay.py) check
gradients, including with frozen embeddings, stochastic hooks on
CPU and CUDA, graph lifetime and Python exceptions.
An early version only checked the gradient flag. A test with
`enable_grad` nested in `inference_mode` exposed an attempt to
save inference tensors, so the decoder checks both flags. The
[training command tests](../tests/rotary_training.py) compare
every gradient and AdamW update with ordinary training, and
[packed restarts](../tests/rotary_tokens.py) combine grouped
attention, chunking and BF16 replay across hosts.

The [eight-layer profile](../workloads/loss_profile/README.md#measure-activation-checkpointing)
measured a drop from 417.7 to 159.8 MiB on bytecode and from 430.6
to 163.9 MiB on native Linux in peak PyTorch allocation on CUDA.
Steps took longer on both devices. This trade-off supports leaving
the switch off by default.
