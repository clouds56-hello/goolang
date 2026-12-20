# RFC 0222 · Train a rotary decoder from a Goo command

**Status** Implemented
**Opened** 2026-12-20
**Related work** [epoch loop](0218-python-training-epoch.md), [decoder](0220-rotary-decoder.md), [deterministic training](0221-deterministic-training.md)

## Problem

The [Python sample](../examples/causal_epoch/host.py) uses a Goo
epoch loop and decoder. The remaining work is to prepare the input
windows, batch them, initialize AdamW and manage the experiment.
A Goo program should perform those tasks with the same data order,
losses and updates. A restart must continue from the next shuffle
without repeating a validation pass.

## Guide

Use separate training and validation files. With PyTorch installed,
run two epochs using bytecode and finish the fourth on the native
host. The native build also needs Clang and matching CPython headers.

```sh
mkdir -p target/rotary
git show f97736c:docs/targets.md > target/rotary/train.md
git show f97736c:docs/macros.md > target/rotary/held_out.md
export GOO_SAVE_STATE=target/rotary/model.pt
GOO_EPOCHS=2 goo run workloads/rotary_train -t python -- target/rotary/train.md target/rotary/held_out.md
GOO_EPOCHS=4 GOO_RESUME="$GOO_SAVE_STATE" goo run workloads/rotary_train -t native -- target/rotary/train.md target/rotary/held_out.md
```

Changing `GOO_HEADS` on the second invocation fails even if the
parameter shapes still agree. Reusing the training file as the
validation file also fails.

## Rules

- Add the `rotary_train` Goo package. Link the decoder, epoch loop
  and tensor support as Goo dependencies. Use PyTorch via the
  existing CPython hosts. Require only the two input paths on the
  command line. This command needs no user-supplied Python driver,
  preinstalled Goo wheels or network access.
- Read two distinct files as raw bytes. Require at least two bytes
  per file. Each window contains up to `GOO_CONTEXT + 1` bytes,
  advancing by `GOO_CONTEXT`. Keep the final short row. After
  shifting, every input byte except the first is a target exactly
  once per epoch. Pad on the right and supply a binary mask. Use
  a PyTorch DataLoader with zero workers and a Goo collator.
  Shuffle only the training windows. Do not drop the last batch.
- Initialize one CPU thread and seed PyTorch before constructing the
  model and AdamW optimizer. Keep the sample's order of construction.
  Evaluate once at epoch zero, then train and validate once per
  epoch. Report mean loss per valid target, correct predictions and
  target count. Validation must not update weights or gradients.
- The following settings define the experiment. Defaults reproduce
  the existing sample's rotary path. Use positive sizes and finite
  rates. Apply the decoder's dimension checks. Accumulation counts
  batches and the last group may be partial.

| Option | Default | Meaning |
| --- | --- | --- |
| `GOO_EPOCHS` | `4` | Total number of completed epochs requested |
| `GOO_SEED` | `42` | Nonnegative PyTorch seed |
| `GOO_CONTEXT` | `64` | Maximum number of targets per window |
| `GOO_BATCH_SIZE` | `8` | Number of rows per batch |
| `GOO_ACCUMULATE` | `3` | Batches per optimizer update |
| `GOO_WIDTH`, `GOO_HEADS`, `GOO_LAYERS`, `GOO_FF_WIDTH` | `64`, `4`, `2`, `128` | Decoder sizes |
| `GOO_LEARNING_RATE` | `0.004` | Positive constant AdamW rate |
| `GOO_MAX_GRAD_NORM` | `1.0` | Clip after token normalization, with zero disabling clipping |
| `GOO_DEVICE` | `cpu` | CPU or the first visible CUDA device with `cuda` |
| `GOO_PRECISION` | `fp32` | FP32 or `bf16` autocast scoped to each forward |
| `GOO_DETERMINISTIC` | `0` | Opt into strict PyTorch algorithms |
| `GOO_SAVE_STATE` | empty | Replace this checkpoint after each completed validation following training |
| `GOO_RESUME` | empty | Continue a trusted checkpoint from an epoch boundary |

- Make the PyTorch algorithm scope reusable as
  `tensors::algorithms::Deterministic::new(enabled)` with the
  standard `with` protocol. Share it with the existing byte trainer.
  Keep the policy and its defaults in each application. Restore
  enabled and warning flags after normal or exceptional exits.
- Give the new checkpoint a distinct format and version. Record
  architecture, options, input digests, completed epoch, updates,
  validation result, weights, optimizer state and CPU generator.
  Include the CUDA generator on GPU and the workspace setting for
  strict CUDA runs. Save primitives and tensors readable using
  `torch.load(..., weights_only=True)`. Never pickle a Goo callback.
- Resume requires matching settings and the same input bytes.
  Ignore path changes, output options and the new epoch target
  when comparing experiments. Reject an earlier target. At the
  same target, do no more training or validation. Restore random
  states after construction and before iterating a loader. Do not
  rerun epoch zero or consume the validation iterator on resume.
- Protect both inputs from checkpoint output, including path aliases.
  Allow the save and restart paths to coincide. Write each state
  to a temporary file in the destination directory and replace
  the destination only after serialization succeeds. A failed
  update or save leaves the last published epoch available.

## Alternatives and costs

A streaming reader would reduce host memory but would change the
sample's global shuffled order. Keeping both files and row views
in memory permits a direct comparison. A step-level restart would
also need the current epoch permutation and any accumulated gradients.
An epoch boundary requires only the next generator states.

## Compatibility

Keep the previous byte trainer, Python model interface and
[Python client](../examples/causal_epoch/host.py) usable independently.
The new command needs PyTorch and a Python-capable build. The data
format is raw bytes with a fixed vocabulary of 256. Reproducibility
depends on matching execution environments.

## Verification

Run the tutorial on both hosts. Compare the Python loader and Goo
program on the same real files and seeds. On short uneven inputs,
compare individual model tensors, AdamW moments, metrics and random
states with a Python loop. Check epoch boundaries, interrupted runs,
file aliases, invalid data, settings mismatches and failed publication.
Exercise CUDA separately when available. Repeat the existing tensor
and byte trainer checks after extracting the shared scope.

## Open questions

How should a streaming version record its shuffle state and verify
the identity of shards without reading the full corpus at startup?

## Decision and evidence

Implemented after self-review. [The Goo command](../workloads/rotary_train/README.md)
matched all five evaluations of the Python sample at seeds 42,
73 and 107. One native epoch followed by three bytecode epochs
matched the entire uninterrupted checkpoint at update 76 for each
seed. The guide's two plus two restart also matched with seed 42.
Both installed decoder wheels loaded those weights.

The [separate loop](../tests/rotary_training.py) checked all 16
batches including masks, six updates, gradients, weights, AdamW
tensors, metrics and random states in FP32 and BF16 on CPU and one
RTX 3080 Ti. Both restart directions passed. The CPU tests changed
bytes while preserving file lengths and timestamps, tried aliases
and malformed checkpoints and injected failed optimizer steps and
partial writes. Each left the last completed epoch intact.

[The shared scope](../packages/tensors/src/algorithms.goo) takes a
fresh snapshot on each entry. Nested uses, repeated uses and failure
cleanup passed. The tensor package, the original trainer's restart
and strict mode checks and the installed training modules passed
again. Epoch checkpoints leave the in-progress shuffle and partial
gradients out of the format. This version keeps both files and row
views in memory.
