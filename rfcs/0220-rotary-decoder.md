# RFC 0220 · A rotary decoder written in Goo

**Status** Implemented
**Opened** 2026-12-20
**Related work** [causal attention](0212-causal-attention.md), [training epochs](0218-python-training-epoch.md), [named callbacks](0219-python-keyword-callbacks.md)

## Problem

A team can move an epoch loop to Goo while keeping a Python model.
Moving the model should preserve the data loader, autograd, optimizer,
module hooks and state dictionary. A useful test is a decoder with
rotary positions and padding, where an incorrect mask can reveal
future labels or let one row influence another.

## Guide

Install `rotary_lm` and `causal_epoch` in the same PyTorch environment.
Build a small model and train it on a batch of two sequences.

```python
import torch
import causal_epoch
import rotary_lm

torch.manual_seed(42)
model = rotary_lm.make_decoder(32, width=16, heads=2, layers=2, ff_width=32)
batch = {
  "input_ids": torch.tensor([[1, 4, 3, 5], [0, 8, 7, 2]]),
  "attention_mask": torch.tensor([[1, 1, 1, 1], [0, 1, 1, 1]]),
}
assert model(**batch).shape == (2, 4, 32)
optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
report = causal_epoch.train_epoch(model, optimizer, [batch])
assert report["tokens"] == 5 and report["updates"] == 1
other = rotary_lm.make_decoder(**model.config)
other.load_state_dict(model.state_dict())
torch.testing.assert_close(other(**batch), model(**batch))
```

`make_decoder(32, width=15, heads=3)` raises `ValueError`. Each
head needs an even number of coordinates for rotation.

## Rules

- Provide a separate `workloads/rotary_lm` package with
  `make_decoder(vocab_size, width=64, heads=4, layers=2, ff_width=128, max_length=512)`.
  Require at least two vocabulary entries and positive integer sizes.
  The width must be divisible by the head count and the head width
  must be even. Validate these conditions before creating parameters.
- Return a PyTorch `nn.Module`. Register the embedding, blocks,
  output normalization and untied vocabulary projection as children.
  Expose a plain `config` dictionary of constructor arguments for
  rebuilding the model. It describes the original architecture.
  Treat it as read-only. Construct on the default PyTorch device,
  then allow `.to(...)` before creating an optimizer.
- A [named Goo callback](0219-python-keyword-callbacks.md) implements
  `forward(input_ids, attention_mask)`. Accept an int64 matrix of
  token IDs on the model device, one sequence per row. Each dimension
  is positive. Time is at most `max_length`. All IDs, including
  padding, are in `[0, vocab_size)`. Accept `None` for an unpadded
  batch, or a same-shape binary bool, int32 or int64 mask on that
  device. Reject bad inputs with `ValueError` before indexing.
- Rows are independent. Position zero is the first present token in
  a row. Advance by one per present token, so inserting padding cannot
  change the positions of later tokens. A present query sees only
  present keys up to and including itself. A padded query may attend
  to itself to keep its softmax finite. Return unnormalized logits
  shaped `[batch, time, vocab_size]`, with zeros at every padded
  position, including a completely padded row. Leave the target shift,
  ignored labels and scoring to the caller.
- Each block first applies RMS normalization with learned scale
  and epsilon `1e-5`. Project queries, keys and values into equally
  sized heads. For each pair `(2i, 2i+1)` of a query or key with
  head width `d`, rotate the pair by `position * 10000^(-2i/d)`
  radians. Use the same rotation for every head. Apply causal
  scaled dot product attention and an output projection, then
  add the original residual.
- Normalize the result again, then add a second residual with
  `down(silu(gate(x)) * up(x))`. The gate and up projections
  each have `ff_width` outputs. Finish the stack with a separate
  RMS normalization and the vocabulary projection. All linear
  layers are bias-free. Use no dropout. Compute the trigonometric
  table at least in FP32, or in FP64 for a double model.
- Save the constructor configuration with the state dictionary.
  Load into a freshly constructed model with the same configuration.
  The registered children own all trainable parameters. The callback
  captures the children, so keep their identities. Copying or
  pickling a whole module and replacing captured children are outside
  this interface.

## Alternatives and costs

Changing the existing byte model in place would change the meaning
of its saved weights. A separate package permits a direct comparison
with an independent PyTorch implementation. A dense padding mask uses
quadratic storage per row. Passing `None` lets PyTorch apply its
causal path directly. Checking token ranges and mask values can
synchronize an accelerator. This interface prioritizes clear errors
and supports short training windows.

## Compatibility

Use bytecode or a native CPython extension. Python-free targets
cannot import PyTorch. Existing `byte_lm` models, checkpoints and
generation APIs stay unchanged. The initial package provides no
tokenizer, cache, distributed launcher or pretrained weights.

## Verification

Check both hosts against an independent decoder with explicit
attention weights and an independent rotation formula. Compare
outputs, padding and causality, gradients and several optimizer
updates. Exercise bad inputs, completely masked rows, unusual
head dimensions, module hooks, device and precision changes and
state transfer. Run the guide and a held-out text experiment with
fresh wheels. Check CUDA separately when hardware permits.

## Open questions

Can a later incremental decoder reuse the same projections and
position numbering for left-padded prompts of different lengths?

## Decision and evidence

Implemented [rotary_lm](../workloads/rotary_lm/README.md) as a
separate Goo package. Both installed hosts worked with the same
Python loader, optimizer and Goo epoch loop. Across seeds 42, 73
and 107, held-out loss fell from 5.73–5.78 to 2.88–2.91 in four
epochs on a small text experiment.

The [tests](../tests/rotary_decoder.py) check an independent
[row-wise reference](../tests/rotary_reference.py), padding,
causality, invalid inputs and every gradient and AdamW state for
three updates. The next update matched exactly after transferring
state in both directions on CPU and on an RTX 3080 Ti. Both hosts
also ran the guide and BF16 autocast checks.
