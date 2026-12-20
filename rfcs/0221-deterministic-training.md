# RFC 0221 · Opt into deterministic training

**Status** Implemented
**Opened** 2026-12-20
**Related work** [causal attention](0212-causal-attention.md), [CUDA checks](../workloads/byte_lm/README.md#check-attention-on-cuda)

## Problem

A seed determines random draws. It cannot force the order of
floating-point reductions in a parallel kernel. On one RTX 3080 Ti,
repeating a 67-step BF16 SDPA job with the same seed changed all 54
parameter tensors. PyTorch's strict deterministic algorithms reproduced
every loss, tensor and optimizer state with the flat loss layout.
Users need a way to request this behavior from the Goo trainer and
keep it through a restart.

## Guide

In a fresh shell, run two CPU updates with bytecode and three more
with the native host. Use an environment with PyTorch and the same
Python interpreter for both runs.

```sh
export GOO_DETERMINISTIC=1 GOO_DEVICE=cpu GOO_SEED=42
export GOO_SAVE_STATE=run.pt GOO_ATTENTION=sdpa GOO_LOSS_LAYOUT=flat
GOO_STEPS=2 goo run workloads/byte_lm -t python
GOO_STEPS=3 GOO_RESUME=run.pt goo run workloads/byte_lm -t native
```

A further `GOO_DETERMINISTIC=0 GOO_RESUME=run.pt` training command
fails before the next update. The saved run requested strict
algorithms. For CUDA, set `CUBLAS_WORKSPACE_CONFIG=:4096:8` in the
shell before launching each process, and use the same GPU, drivers
and PyTorch build throughout the experiment.

## Rules

- Recognize `GOO_DETERMINISTIC=0` or `1` for single-process training
  and `fine_tune` in `byte_lm`. An absent option has the existing
  behavior. Reject any other value for those commands. The option
  leaves inference, scoring, export and other workloads alone.
- With `1`, call `torch.use_deterministic_algorithms(True)` with
  strict errors before setup and keep the setting through validation
  and saving. Restore both the previous enabled flag and warning mode
  on leaving the training scope, including after a Python exception.
  With `0` leave both flags untouched.
- For strict CUDA training, use `flat` loss when `GOO_LOSS_LAYOUT`
  is absent. Reject an explicit `sequence` layout with a diagnostic
  pointing to `flat`. The sequence reduction failed strict execution
  on the tested GPU. CPU retains the usual choice of either layout.
- Respect the caller's cuBLAS workspace environment. Record its
  exact string, or an empty string when unset, in strict CUDA training
  state. PyTorch can reject an operation that has no deterministic
  implementation in the current environment. Propagate the error
  without falling back to a weaker mode.
- Record `deterministic: true` in the settings of strict full
  checkpoints, including intermediate and best states. Require
  agreement on the mode, layout and recorded workspace before
  loading a training state. Check the boolean as a boolean. Omit
  these additional fields in ordinary runs, preserving compatibility
  with existing files. Keep inference weights independent of this
  training option.
- The caller still controls seed, hardware, data, optimizer,
  precision, algorithm choices, library versions and other sources of
  variation. The PyTorch switch cannot cover arbitrary extensions.
  Bitwise reproducibility across devices, versions or different
  training policies is outside this contract.

## Alternatives and costs

Enabling strict algorithms for all runs could reject existing workloads
or increase their running time. A warning mode would let divergent
operations execute. Scoping an opt-in setting gives the caller an
explicit choice. The setting affects the process during training.
Applications that share an interpreter with independent training
threads should configure their policy at process startup and use
the library functions directly.

## Compatibility

Existing default runs, old checkpoints, raw state dictionaries and
Python API calls retain their behavior. Rebuilding from a strict
training checkpoint requires a reader that understands these
settings. Installing or importing a Goo wheel never changes the
determinism flags.

## Verification

Compare an uninterrupted run with restarts on both hosts on CPU
and, when available, with the longer BF16 SDPA shape on CUDA. Check
each optimizer tensor, model state, probe, next input state and random
generator. Include mismatched or malformed settings, protected output
files and a failed training scope with a preexisting warning mode.
Exercise fine-tuning, imports and default training. Measure the cost
on the same device and shape.

## Open questions

Which conditions would allow the same guarantee to be tested for
multi-process training and third-party custom kernels?

## Decision and evidence

Implemented strict algorithms as a scoped option for both training
commands. [CPU checks](../tests/deterministic.py) compare a complete
run with a 2 + 3 restart and exercise previous warning settings,
injected failures and file preservation. [CUDA checks](../tests/cuda_training.py)
matched all fields for 23 + 44 and 35 + 32 steps against the same
67-step state on both hosts in FP32 and BF16.

On a shared RTX 3080 Ti, enabling strict mode reduced median BF16
throughput by about 16% on bytecode and 11% on native for one
[128-step workload](../workloads/byte_lm/README.md#measure-the-cost).
The measured cost and the unsupported sequence reduction are
reasons to keep the setting explicit.
