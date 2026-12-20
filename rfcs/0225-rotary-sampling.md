# RFC 0225 · Sample continuations from saved rotary checkpoints

**Status** Proposed
**Opened** 2026-12-20
**Related work** [byte generation](0186-token-generation.md), [epoch checkpoints](0222-rotary-training-command.md), [batched rotary generation](0223-rotary-generation.md)

## Problem

A user can train and save a rotary decoder entirely in Goo.
Continuing a prompt from those weights still requires a separate
loader. The model operates on arbitrary bytes, so a text argument
and a decoded string would lose some inputs and outputs. Seeded
sampling should work the same way in the Goo command and in Python.

## Guide

After [training the example](../workloads/rotary_train/README.md#try-a-restart),
use the final checkpoint with either host.

```sh
printf 'The compiler ' > target/rotary/prompt.bin
GOO_SEED=73 GOO_TEMPERATURE=0.8 GOO_TOP_K=12 target/release/goo run workloads/rotary_train -t python -- generate target/rotary/model.pt target/rotary/prompt.bin target/rotary/result.bin
wc -c < target/rotary/result.bin
```

The result has the 13 original bytes and 32 new ones. It can contain
any byte. Use `-t native` to run the same command with a native
executable. Both hosts need CPython and PyTorch. Passing the model
or prompt as the destination fails, including through a hard link.

For a Python client with the [decoder wheel](../workloads/rotary_lm/README.md)
installed, the same request is

```python
from pathlib import Path
import torch
import rotary_lm

root = Path("target/rotary")
state = torch.load(root / "model.pt", weights_only=True, map_location="cpu")
model = rotary_lm.make_decoder(**state["settings"]["config"])
model.load_state_dict(state["model"])
prompt = torch.tensor([list((root / "prompt.bin").read_bytes())])
torch.set_num_threads(1)
ids = rotary_lm.generate(model, prompt, temperature=0.8, top_k=12, seed=73)
assert bytes(ids[0].tolist()) == (root / "result.bin").read_bytes()
```

## Rules

- Add `generate MODEL PROMPT OUTPUT` to `rotary_train`. Keep the
  two-path training invocation unchanged, even for a training file
  named `generate`. Require distinct files and an existing parent
  directory for the output. Accept a nonempty prompt fitting the
  checkpoint's `max_length`. Use the same padding-free ID order as
  a Python client. Write the exact prompt followed by generated
  bytes, with no text conversion, header, separator or added newline.
  Publish atomically beside the output with private permissions.
  On failure preserve any previous output and both input files.
- Accept a trusted `goo.rotary_train` version 1 state. Load on CPU
  with `weights_only=True`. Check the header, byte vocabulary,
  decoder dimensions, parameter keys, shapes and finite FP32 weights.
  Use the configuration from the checkpoint. Inference needs neither
  original corpus nor optimizer, metrics, loader or saved random
  state. Do not take an optimizer step or change the checkpoint.
- Use one CPU thread and the existing `GOO_DEVICE` and
  `GOO_DETERMINISTIC` options. Inference uses the stored FP32
  parameters, also for a model trained with BF16 autocast.
  Loading and sampling must leave the caller's PyTorch random
  generators and algorithm selection flags unchanged.
- Keep the first five `rotary_lm.generate` arguments unchanged.
  Append `temperature=0.0`, `top_k=0`, `seed=42` and `stop_id=-1`.
  Use the same argument order from Goo. Retain `use_cache=True`
  and the padded and sliding behavior of RFC 0223. Extend the
  fixed-length rule only when stopping is explicitly requested.
- Share the selection and stopping rules with the original byte
  trainer through `tensors::sampling`. The new command maps the
  following environment variables to the function.

| Option | Default | Contract |
| --- | ---: | --- |
| `GOO_NEW_TOKENS` | 32 | Zero through 2,147,483,647 subject to memory |
| `GOO_KV_CACHE` | 1 | Zero for full prefixes or one for cached attention |
| `GOO_TEMPERATURE` | 0.0 | Finite, nonnegative. Zero selects greedy decoding |
| `GOO_TOP_K` | 0 | Zero uses the whole vocabulary. Otherwise use at most the vocabulary size |
| `GOO_SEED` | 42 | Integer from zero through 2⁶³ − 1 for a request-local generator |
| `GOO_STOP_ID` | −1 | A vocabulary ID, with −1 disabling stopping |

- Validate options even on zero-token calls. A temperature of zero
  or `top_k=1` selects the first maximum. Otherwise, take all scores
  or the `top_k` largest in PyTorch order, subtract the greatest in
  FP64, divide by temperature and apply softmax. Draw once for the
  batch with `torch.multinomial` and a device-local generator.
  Map sampled indices back to token IDs. Reproducibility assumes
  matching software, weights, device, prompt, batch and options.
- Stop a row after generating the stop ID. A stop ID in the prompt
  has no effect. Keep drawing for all rows, filling finished rows
  with the stop ID until the last row stops or the budget runs out.
  Return only the columns through the final prediction. The stop ID
  is included. Do not expose unused output storage.

## Alternatives and costs

A text interface needs an encoding and a policy for invalid output.
Binary files let clients choose their own interpretation. An
inference-only export could omit optimizer storage on disk. Reusing
the training file means a single model source today, at the cost
of reading the entire checkpoint. A separate sampler for each
decoder would risk divergent sampling and stop behavior.

## Compatibility

Preserve existing invocations, including all greedy calls, and keep
the original byte trainer's public arguments, defaults and formats.
Sampling differences near ties are possible across hardware, cache
modes and library versions. No network access or package installation
is part of the command.

## Verification

Compare the command, decoder wheels and an independent Python
sampling loop, including a real checkpoint, binary prompts, left
padding, unequal stopping, sliding windows, zero and tiny
temperatures, invalid values and repeatability. Check file aliases,
malformed checkpoints and interrupted writes. Rerun the byte trainer
generation tests and exercise both hosts on CPU and available CUDA.

## Open questions

Should an inference export include a tokenizer alongside the weights
or require the caller to provide IDs?

## Decision and evidence

Proposed to make the training checkpoint directly useful from the
Goo command and to share seeded sampling across both decoders.
