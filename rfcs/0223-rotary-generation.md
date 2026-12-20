# RFC 0223 · Batched rotary generation with cached attention

**Status** Implemented
**Opened** 2026-12-20
**Related work** [attention cache](0215-generation-cache.md), [rotary decoder](0220-rotary-decoder.md), [training command](0222-rotary-training-command.md)

## Problem

The decoder can score training batches. To continue a prompt,
a caller currently has to find each row's last token, extend its
mask and recompute the prefix after each prediction. That repeats
work proportional to the prompt length in every layer. A batch
with unequal row lengths must also keep the position numbers that
each row would have in isolation.

## Guide

Install [the decoder](../workloads/rotary_lm/README.md). Run this
example with either wheel on CPU.

```python
import torch
import rotary_lm

torch.manual_seed(42)
model = rotary_lm.make_decoder(32, width=16, heads=2, max_length=12)
ids = torch.tensor([[0, 0, 5, 6], [4, 3, 2, 1]])
mask = torch.tensor([[0, 0, 1, 1], [1, 1, 1, 1]])
batch = rotary_lm.generate(model, ids, mask, max_new_tokens=5)
alone = rotary_lm.generate(model, ids[:1, 2:], max_new_tokens=5, use_cache=False)
assert batch.shape == (2, 9)
assert torch.equal(batch[:, :4], ids)
assert torch.equal(batch[:1, 4:], alone[:, 2:])
```

An entirely masked row has no last token. Passing
`torch.zeros_like(mask)` as the mask raises `ValueError`.
Goo callers import `rotary_lm::generation::generate` and handle
a `Result<PyObject, str>`. A Python-capable host with PyTorch is
required for both interfaces.

## Rules

- Export `generate(model, input_ids, attention_mask=None,
  max_new_tokens=32, use_cache=True)` from `rotary_lm`.
  Use a model returned by `make_decoder` with its original modules
  and configuration. Generation uses the registered submodules
  directly. Arbitrary replacements of the root forward method are
  outside this API.
- Follow the [decoder's input checks](0220-rotary-decoder.md).
  The prompt is a dense nonempty int64 matrix on the model device
  with at most `max_length` columns. Every ID, including padding,
  must be in range. A supplied mask must be Boolean, int32 or int64
  with binary values, the same shape and device. Require at least
  one present token in every row. Accept zero through 2,147,483,647
  requested tokens subject to available memory.
- Preserve the original prompt columns exactly in a fresh int64
  result on the same device. Append the requested number of tokens
  to every row. Zero tokens returns an independent copy after
  validating the request. Do not modify the input IDs or mask.
- For the calculation, ignore masked columns. Compact each row's
  present tokens in order, right-align them and append predictions
  as present tokens. This supports left padding, right padding and
  interior gaps. At each step use at most the latest `max_length`
  present tokens in that row. Count rotary positions from zero
  among those tokens. Take the first maximum of the final score
  vector. Do not stop on any particular ID.
- With `use_cache=False` score each whole visible prefix. With
  caching, store each block's rotated keys and its values during
  the prompt pass. For the next forward, project only the new
  token. Its single query sees every present cached key including
  its own. Never read unfilled slots. Allocate at most
  `min(max_length, prompt_width + max_new_tokens - 1)` time slots
  per layer. Skip the cache if no step can reuse it.
- When the window slides, recompute the visible prefix. Higher
  layers' cached keys and values can depend on the evicted token.
  Reusing them would change the model even if rotary angles were
  adjusted. Keep each cache local to a single call. Preserve the
  ordinary training forward and checkpoint layout.
- Use evaluation mode and the model's own precision with gradients
  and autocast disabled inside the call. Restore individual module
  training flags, gradient mode, autocast and PyTorch random states
  on success or exception. Reuse a `tensors::modes::ModuleModes`
  guard across the two decoder families and the epoch evaluator.
  `ModuleModes::capture(model)` snapshots each training flag. Enter
  the guard before calling `model.eval()` so even a failing mode
  change can be unwound. The guard only restores the flags.
- Report invalid requests through Goo errors and Python
  `ValueError`. Existing Python exceptions from hooks propagate.
  Different attention and projection shapes can round scores
  differently. Greedy IDs may differ near a tie.

## Alternatives and costs

Decoding each row separately avoids all padding but splits the
model calls. A fixed buffer per layer lets a batch share those
calls at the cost of reserving space for padded columns. Computing
all prefixes uses less persistent storage and gives a comparison
path on short prompts. Caching saves work only until the first
eviction. A streaming cache with eviction would define a different
attention history.

## Compatibility

This adds a function to the Python and Goo interfaces. The training
command, saved models and the existing byte trainer's generation
options keep their behavior. A generation request has no effect on
subsequent training.

## Verification

Check the example and rejected inputs on both hosts. Compare each
step's scores to a separate row-wise implementation with explicit
attention. Check IDs, padding, cache capacity and projection widths,
mixed training flags, existing gradients, exceptions and a training
step after decoding. Test the context boundary and evictions. Time
short and long prompt batches and report the extra key and value
storage. Exercise CUDA where available. Recheck the existing
evaluators and both installed wheel types.

## Open questions

Which request sizes benefit from a different cache layout or a
serving model with a persistent sliding history?

## Decision and evidence

Implemented after self-review. The [two paths](../workloads/rotary_lm/src/generation.goo)
share input validation and rotary projections with the training
forward. Stable compaction gives each row the history used by
the independent unpadded reference. Resetting at eviction preserves
that history in every block. Each call keeps its own cache.

[The generation tests](../tests/rotary_generation.py) matched all
greedy IDs. Per-step scores differed from the separate implementation
by at most 7.16 × 10⁻⁷ on CPU and 4.77 × 10⁻⁷ on CUDA in FP32,
and below 10⁻¹⁵ in FP64. Tests checked the actual attention shapes
and storage, pre-existing gradients, interrupted mode changes and
hooks, and the next training update. The existing epoch, model,
generation, validation, recovery and installed-wheel clients passed
again on both hosts. The mixed-mode guard also passed nested use.

At two rows of 1,024 columns, the [benchmark](../workloads/rotary_lm/README.md#compare-full-and-cached-decoding)
measured 19.5 to 381 new tokens/s on one CPU thread for bytecode
and 18.8 to 291.5 for native, using 4,220 KiB for keys and values.
The sliding case and all sizes on a shared RTX 3080 Ti had
overlapping ranges. The full-prefix option remains useful for
comparisons on the actual serving device.
