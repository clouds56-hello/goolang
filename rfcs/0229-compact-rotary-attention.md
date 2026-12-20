# RFC 0229 · Compact padded sequences for rotary attention

**Status** Implemented
**Opened** 2026-12-20
**Related work** [rotary decoder](0220-rotary-decoder.md), [generation](0223-rotary-generation.md), [update restarts](0227-rotary-update-restarts.md), [packed inputs](0228-rotary-token-ids.md)

## Problem

A caller supplies a mask with one element per input token. The
decoder expands it into a square attention mask for every row,
even when the caller simply padded the ends of short rows. At
4,096 columns and four rows, this Boolean tensor alone is 64 MiB.
PyTorch can also need workspace or floating-point copies for
an explicit mask. Causal attention already hides every future
key. Arrange the inputs so every padded key is in the future
of every real query in its own row.

## Guide

With a fresh [decoder wheel](../workloads/rotary_lm/README.md),
use the same weights and input layout in both cases.

```python
import torch
import rotary_lm

torch.manual_seed(42)
dense = rotary_lm.make_decoder(256)
compact = rotary_lm.make_decoder(256, compact_attention=True)
compact.load_state_dict(dense.state_dict())
ids = torch.tensor([[1, 2, 3, 0], [0, 7, 0, 9], [0, 0, 0, 0]])
keep = ids != 0
expected = dense(ids, keep)
actual = compact(ids, keep)
torch.testing.assert_close(actual, expected, rtol=1e-5, atol=1e-6)
assert not actual[~keep].any()
actual.square().mean().backward()
assert all(p.grad.isfinite().all() for p in compact.parameters())
```

The [Goo training command](../workloads/rotary_train/README.md)
accepts the choice for any sampler or token format. From the
repository root with the streaming example files available, run

```sh
export CUDA_VISIBLE_DEVICES=""
export GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=4 GOO_CORPUS_FORMAT=shards
export GOO_EPOCHS=2 GOO_COMPACT_ATTENTION=1 GOO_SAVE_STATE=target/stream/compact.pt
GOO_MAX_UPDATES=5 target/release/goo run workloads/rotary_train -t python -- target/stream/train.json target/stream/held_out.md
GOO_RESUME="$GOO_SAVE_STATE" target/release/goo run workloads/rotary_train -t native -- target/stream/train.json target/stream/held_out.md
```

Setting `GOO_COMPACT_ATTENTION=0` only in the second command fails
the settings check. Use the same implementation for a restart.

## Rules

- Append `compact_attention: bool = false` to `make_decoder`.
  Preserve all existing arguments, names, defaults, model children,
  parameter shapes, rotary bases and forward inputs. Add the key
  `compact_attention=True` to `model.config` only when enabled.
  Keep all default configurations and their checkpoints unchanged.
- In compact forward mode validate all IDs and mask entries first.
  Require the same shapes, devices and dtypes as RFC 0220. Reject
  out-of-range IDs even in padding. Accept arbitrary gaps, left
  and right padding, fully masked rows and strided tensors. Leave
  the caller's inputs and masks intact.
- For no mask or an all-present mask, use ordinary causal attention.
  If each row is a prefix of real tokens followed by padding,
  leave those columns in place. Otherwise, stably move real tokens
  to the beginning of each row. Keep each row independent and the
  total number of columns unchanged. The first real token has
  rotary position zero. Padding comes after the last real token.
- Apply PyTorch scaled dot product attention with `is_causal=True`
  and no explicit mask. A real query can see every earlier real
  key in its row and itself. A padded query can see earlier keys,
  but its output cannot affect a real query in any later layer.
  Restore the original order before returning scores. Zero the
  logits at every padded location. Padded positions contribute
  no gradient. Do not materialize a tensor of shape
  `[time, time]` or `[batch, 1, time, time]` in the compact Goo
  path. Storage for the column mapping is linear in input size.
- This option applies to `model.forward` in training and evaluation.
  The generation APIs keep their existing prompt handling, sliding
  and key/value cache behavior. Both generation commands accept
  saved weights from either forward implementation.
- `GOO_COMPACT_ATTENTION` accepts `0` (default) and `1`. Save
  the selected mode with the constructor configuration in complete
  and partial checkpoints. Require a matching setting when resuming.
  Loading a state dictionary directly into another mode is allowed.
  Device backends can use different reductions for the two paths.
  Do not promise bitwise equality across those paths.

## Alternatives and costs

Dropping the mask on every input would let a real query see
left padding or internal gaps. Sorting every row would add work
even for right-padded inputs. Stable packing by cumulative counts
uses one destination per original token. An opt-in flag keeps
older runs on the same path. Compacting and checking masks costs
extra operations. The implementation still computes padded tokens
and the underlying attention algorithm can use quadratic time
or memory. The choice of kernel belongs to PyTorch.

## Compatibility

Both hosts require CPython and PyTorch. This preserves the masked
logit and gradient contract, including all-padding batches. Internal
hooks on the embedding or blocks can observe compact column order.
Callers needing original column order at those layers can continue
using the default. No change to portable data processing is needed.

## Verification

Check output order, causal isolation, padding gradients and optimizer
steps against the dense implementation and an independent row-wise
reference. Verify that compact calls skip explicit square masks at
runtime. Check CPU and available CUDA, both hosts, FP64 and FP32,
BF16 autocast, both checkpoint versions, exact same-mode restarts,
generation and old files. Measure peak memory and repeated forward
and backward passes on equal inputs. Include cases where the new
path costs more.

## Open questions

Should right padding be the default fast path in a future model
version, and how should generation handle a compact prompt cache?

## Decision and evidence

Implemented the opt-in mode in the [layout](../workloads/rotary_lm/src/layout.goo),
[decoder](../workloads/rotary_lm/src/decoder.goo) and
[trainer](../workloads/rotary_train/README.md). The default stays
dense for masked batches. Existing byte, shuffled and packed
checkpoints loaded and reproduced saved prompts on the new hosts.

The [layout checks](../tests/rotary_compact.py) inspect SDPA, token
order and all 128 seven-column masks. Both module formats matched
the dense logits and gradients in FP64 on CPU and CUDA. Against
the [row-wise reference](../tests/rotary_reference.py), compact
FP32 maximum gradient error was below 1e-8 and BF16 maximum
relative gradient error was below 0.009 on both devices. Both
installed wheels passed the decoder checks. The [trainer tests](../tests/rotary_training.py)
verified restarts, inputs, optimizer, random state and generations
from either checkpoint version. The CPU guide run matched a
continuous 92-update checkpoint.

The [profile](../workloads/attention_profile/README.md) recorded
a peak allocation of 192.2 MiB with compact BF16 attention and
496.7 MiB with explicit masks for four right-padded 4,096-column
rows on a shared RTX 3080 Ti. Short runs could cost more time.
A strict BF16 restart on the same device switched hosts after
update one and matched the uninterrupted compact run at update
six. Final validation loss was 3.964813, compared with 3.964976
for a separate dense run. Different kernels and the cost of
packing support leaving the choice explicit.
