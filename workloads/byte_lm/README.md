# Train a byte-level language model in Goo

This workload runs a small causal transformer on CPU or CUDA. The training
program is written in Goo. It imports PyTorch for tensors, automatic
differentiation and optimization. The default corpus is embedded, so a run
needs no dataset or pretrained weights. The model is deliberately small
enough for a short correctness test. [Learn a tokenizer in Goo](../../packages/bpe/README.md#fit-train-and-generate)
or [train on packed token IDs](#train-on-packed-token-ids) prepared with
an existing tokenizer.

From the checkout, select a matching CPython environment with PyTorch.
`goo` defaults to bytecode for Python 3.14. Pass `--python-version 3.12` or
`--python-version 3.13` if needed. Use `GOO_PYTHON` to select a specific
interpreter.

```sh
goo run workloads/byte_lm -t python
goo test workloads/byte_lm -t python
GOO_DEVICE=cuda goo run workloads/byte_lm -t python
```

On Linux with Clang and matching CPython development files, use
[native Python hosting](../../docs/native.md#host-python-in-a-native-executable)
to compile the Goo training loop ahead of time. PyTorch still performs
the tensor operations and owns the model parameters.

```sh
goo build workloads/byte_lm -t native -o byte_lm
./byte_lm
GOO_DEVICE=cuda ./byte_lm
goo test workloads/byte_lm -t native
```

The program reports training loss every 16 steps. It compares the same
batch before and after training. This is a check that learning takes
place. To measure loss on unseen examples, use a separate
[validation corpus](#evaluate-held-out-text).

## Run from a Python environment

Build the [Python wheels](../../docs/python.md#install-a-compiled-module)
once, then copy them to a project with the same CPython minor version.
These commands target CPython 3.14 on Linux x86-64. The kernel
extension needs matching headers and Clang at build time.

```sh
goo wheel workloads/byte_lm --out-dir target/wheels
goo wheel workloads/train_ops -t extension --requires torch --out-dir target/wheels
```

The [trainer manifest](Goo.toml) and [tensors package](../../packages/tensors/Goo.toml)
both declare `torch`. The wheel records [one combined requirement](../../docs/python.md#keep-wheel-settings-in-gootoml).
The kernel package can also run on CPU buffers alone, so its training
build adds the requirement on the command line.

In a clean environment with PyTorch already installed, run these
commands from the directory containing the wheels.

```sh
python3 -m pip install --no-index byte_lm-0.1.0-cp314-none-any.whl train_ops-0.1.0-cp314-cp314-linux_x86_64.whl
GOO_MODEL=kernel GOO_STEPS=3 GOO_SAVE_STATE=run.pt python3 -I -m byte_lm
GOO_MODEL=kernel GOO_STEPS=2 GOO_RESUME=run.pt python3 -I -m byte_lm
```

The second run resumes at step 3 and finishes at step 5. Use the
bytecode wheel for `python3 -m byte_lm`. For imports from an existing
client, either the bytecode wheel or a native `byte_lm` extension
works. The default model with AdamW uses only the `byte_lm` wheel
and PyTorch.

The trainer opts into [per-call defaults](../../docs/python.md#offer-defaults-to-python-callers)
on its main Python entry points. Try one CPU update with the installed
module. Only the context length differs from the default settings.

```python
import torch
import byte_lm

model = byte_lm.create_transformer(options={"context": 5})
optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
rows = byte_lm.token_windows(b"abcdefghi", context=5)
loss = byte_lm.train_adamw(model, optimizer, inputs=rows[:, :-1], targets=rows[:, 1:])
assert loss.isfinite() and not loss.requires_grad
```

`create_model()` and `create_transformer()` use CPU. The latter
creates a fresh options dictionary on each call. A kernel model
takes `create_kernel_transformer(device, kernels)` plus optional
`options`. `token_windows` defaults to `u8`, 256 classes, 16 tokens
and CPU. Set `bf16=True` on `train_adamw` to enable autocast.

## Configure training

The workload reads settings through [`std::env`](../../docs/standard_library.md#arguments-and-settings).

| Environment variable | Default | Effect |
| --- | --- | --- |
| `GOO_DEVICE` | `cpu` | PyTorch device, for example `cuda` or `cuda:0` |
| `GOO_MODEL` | `default` | GELU and LayerNorm, or `kernel` for squared ReLU and RMSNorm using Goo kernels |
| `GOO_TIE_EMBEDDINGS` | `0` | [Share the token and prediction weights](#share-token-embeddings) when set to `1` |
| `GOO_LAYERS` | `1` | Number of independently initialized transformer layers, from 1 to 256 |
| `GOO_WIDTH` | `32` | Hidden components per token, from 1 to 32,768 |
| `GOO_HEADS` | `4` | Attention heads in each layer, a positive divisor of `GOO_WIDTH` |
| `GOO_FF_WIDTH` | Twice `GOO_WIDTH` | Feed-forward projection size, from 1 to 131,072 |
| `GOO_CONTEXT` | `16` | Maximum number of input tokens per row, from 1 to 8,192 |
| `GOO_BATCH_SIZE` | `16` | Rows in a full training batch, from 1 to 4,096 |
| `GOO_ATTENTION` | `masked` | Use [`sdpa`](#choose-causal-attention) to pass a causal flag directly to scaled dot product attention |
| `GOO_ACTIVATION_CHECKPOINTING` | `0` | [Recompute transformer layers](#recompute-transformer-layers-during-backward) to save memory when set to `1` |
| `GOO_MICRO_BATCH_SIZE` | `GOO_BATCH_SIZE` | Rows per forward pass for an update, probe or validation, from 1 to the full batch size |
| `GOO_OPTIMIZER` | `adamw` | PyTorch AdamW or `clipped_sgd` using Goo kernels |
| `GOO_MAX_GRAD_NORM` | `0` | [Limit the full batch gradient norm](#clip-the-global-gradient-norm) before each optimizer step |
| `GOO_LEARNING_RATE` | `0.003` or `0.1` | Positive, finite peak for AdamW or clipped SGD respectively |
| `GOO_WARMUP_STEPS` | `0` | Reach the peak linearly over this many optimizer updates |
| `GOO_DECAY_END` | `0` | Global update at which cosine decay reaches its floor, or zero to disable decay |
| `GOO_MIN_LEARNING_RATE` | `0` | Final rate between zero and the peak, positive only with decay |
| `GOO_PRECISION` | `fp32` | Full precision or `bf16` for mixed-precision training |
| `GOO_DETERMINISTIC` | `0` | Request [strict PyTorch algorithms](#repeat-a-training-run-on-one-device) for training |
| `GOO_LOSS_LAYOUT` | `sequence` | Use `flat` for one contiguous score row per token. Strict CUDA training selects `flat` |
| `GOO_STEPS` | `64` | Number of additional optimizer updates, from 1 to 2,147,483,647 |
| `GOO_CUDA_GRAPH` | `0` | Set to `1` to capture and replay the training step on CUDA with the random sampler |
| `GOO_TIMING` | `0` | Set to `1` to report training seconds and tokens per second |
| `GOO_CORPUS` | Embedded lines | Path to a file or manifest with at least `GOO_CONTEXT + 1` IDs per file |
| `GOO_VOCAB_SIZE` | `256` or the supplied vocabulary size | Number of model token IDs, from 2 to 262,144 |
| `GOO_BPE_VOCAB` | Empty | [Save the fitted merge rules](#save-the-tokenizer-with-the-checkpoint) with a packed model |
| `GOO_CORPUS_FORMAT` | `text` | Use `jsonl` for records, `u16le` or `u32le` for ID files or `shards` for a manifest |
| `GOO_TEXT_FIELD` | `text` | Required string member of each JSON object |
| `GOO_SAMPLER` | `random` | Draw with replacement, use `stream` for consecutive windows or `shuffle` to reorder groups of windows |
| `GOO_SEED` | `42` | Seed PyTorch and the separate Goo shuffle generator, from 0 to 9,223,372,036,854,775,807 |
| `GOO_SHUFFLE_BATCHES` | `16` | Batches per group for `shuffle` only, from 1 to 256 |
| `GOO_CHUNK_CHARS` | `4096` | Stream 1 to 65,536 text characters, extracted JSON Lines bytes or packed IDs per read |
| `GOO_CHECKPOINT` | Empty | When supplied, write the final model weights to this file, replacing existing contents |
| `GOO_BEST_STATE` | Empty | [Save the state with lowest validation loss](#save-the-best-validation-checkpoint) when evaluation improves |
| `GOO_SAVE_STATE` | Empty | Write restartable training state at the end |
| `GOO_SAVE_EVERY` | `0` | Also save every N completed updates, up to 2,147,483,647. Zero disables periodic saves |
| `GOO_RESUME` | Empty | Load trusted training state before the next update |
| `GOO_EVAL_CORPUS` | Empty | Also evaluate the model on this separate file |
| `GOO_EVAL_FORMAT` | `text` | Same choices as `GOO_CORPUS_FORMAT`, independent of the training format |
| `GOO_EVAL_TEXT_FIELD` | `text` | String field to read from validation records |
| `GOO_EVAL_EVERY` | `0` | Also validate every N updates. Zero selects final evaluation only |

`GOO_CHECKPOINT` writes the model's state dictionary for Python inference.
It omits the optimizer and random number generator state.
Recreate the same model variant and dimensions when loading weights.
The default final LayerNorm has a bias, while RMSNorm has only a weight.

## Choose transformer dimensions

This CPU run trains a four-layer model on [the target guide](../../docs/targets.md)
and checks predictions on [a different document](../../docs/macros.md).
Both files ship with the project. Run from the repository root.

```sh
GOO_LAYERS=4 GOO_WIDTH=128 GOO_HEADS=8 GOO_FF_WIDTH=512 \
  GOO_CORPUS=docs/targets.md GOO_EVAL_CORPUS=docs/macros.md \
  GOO_STEPS=32 GOO_LOSS_LAYOUT=flat GOO_EVAL_EVERY=16 \
  goo run workloads/byte_lm -t native
```

On a Ryzen 9 5900X with PyTorch 2.15.0, the native and Python bytecode
trainers produced identical values for all 861,184 parameters. The
fixed probe loss went from 5.7395 to 3.0063. Validation loss over 4,868
held-out byte predictions was 3.5160 at step 16 and 3.3365 at step 32.
To reproduce these values, use both documents from commit `f97736c`.
Use a representative corpus and tokenizer for your own measurements.

The [model](src/model.goo) uses [causal attention](#choose-causal-attention) in every
layer. Each layer owns separate weights. The attention heads divide
the hidden width equally. A width of 64 works with eight heads and
fails with six. The limits in the table apply to individual settings.
The full model, gradients, optimizer state and activations must fit
in memory together.

The installed Python API takes a dictionary with the same dimensions
and no environment overrides. Use plain integers for the dimensions.
Omit a key to use
its default. This example uses 64 hidden components, two layers and
the default 256-entry byte vocabulary.

```python
import torch
import byte_lm

options = dict(width=64, heads=8, layers=2, ff_width=192)
model = byte_lm.create_transformer("cpu", options)
assert byte_lm.model_config(model) == dict(options, vocab_size=256)
tokens = torch.arange(16).reshape(2, 8)
assert byte_lm.logits(model, tokens).shape == (2, 8, 256)
```

Pass `vocab_size` for another tokenizer. With the [kernel variant](#train-with-differentiable-goo-kernels),
call `create_kernel_transformer(device, train_ops, options)`.
`model_config(model)` returns a fresh dictionary you can keep with
weights. Save the model variant separately. A one-layer checkpoint
uses the original `layer` key. Deeper models register their blocks
under `layers.0`, `layers.1` and so on.

The [independent PyTorch checks](../../tests/transformer.py) compare
initialization, causal prefixes, gradients and updated parameters.
They include a four-layer model with a vocabulary of 4,096 and
1,848,064 parameters. See [RFC 0180](../../rfcs/0180-transformer-dimensions.md).

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_dimensions -- --ignored --nocapture
```

## Share token embeddings

For a large vocabulary, use the same parameter for token lookup
and output prediction. Both [transformer variants](src/model.goo)
support this option. The output bias and position embeddings remain
separate. Keep the same sharing choice across a restart.

```sh
GOO_TIE_EMBEDDINGS=1 GOO_STEPS=3 GOO_SAVE_STATE=tied.pt goo run workloads/byte_lm -t python
GOO_TIE_EMBEDDINGS=1 GOO_STEPS=2 GOO_RESUME=tied.pt GOO_SAVE_STATE=tied.pt goo run workloads/byte_lm -t native
goo run workloads/byte_lm -t python -- generate tied.pt "the sun"
```

These five steps exercise the checkpoint path. Expect noisy output.
For a Python project, use a Boolean in the options dictionary.

```python
import torch
import byte_lm

model = byte_lm.create_transformer(options={"vocab_size": 512, "tie_embeddings": True})
weight = model["tokens"].weight
assert weight is model["head"].weight
assert sum(p is weight for p in model.parameters()) == 1
options = byte_lm.model_config(model)
assert options["tie_embeddings"] is True
torch.save(model.state_dict(), "shared.pt")
loaded = byte_lm.load_weights("shared.pt", options=options)
assert loaded["tokens"].weight is loaded["head"].weight
```

Use `model.parameters()` to construct the optimizer. PyTorch adds
both gradient contributions and visits this shared parameter once.
The [reference tests](../../tests/transformer.py) split the two
paths, measure them separately and compare their sum with the
shared gradient, including uneven microbatches.

The model uses the output layer's initial values. It can learn
different predictions from a model with independent weights,
including with the same seed. Sharing is off by default. The
[loader](src/inference.goo) restores the parameter identity on the
requested device. Save the state dictionary intact. Copying tensors
one key at a time can break the shared storage, and the loader
rejects independent `tokens.weight` and `head.weight` tensors for
a shared model. A full checkpoint remembers this choice. Older
models with separate weights need no changes.

### Measure sharing costs

Run the [benchmark](../../scripts/benchmark_loss.ts) from the
repository root with a release compiler and PyTorch installed.
It alternates fresh processes, resets the input generator after
initialization, and checks tensor sizes after the timed steps.
The default experiment uses width 256, four heads, one layer, four
rows, context 16, the flat loss and AdamW. Run from a clean shell.

```sh
cargo build --release --locked
GOO_VOCAB_SIZE=512 GOO_STEPS=6 bun scripts/benchmark_loss.ts --embeddings
GOO_VOCAB_SIZE=32768 GOO_STEPS=6 bun scripts/benchmark_loss.ts --embeddings
```

On a Linux x86-64 Ryzen 9 5900X with PyTorch 2.15.0, CPython 3.14
and one PyTorch thread, both hosts measured the following live FP32
tensors. The two moments exclude AdamW's scalar step counters.

| Entries | Weights | Parameters | Weights (MiB) | Gradients (MiB) | Moments (MiB) |
| ---: | --- | ---: | ---: | ---: | ---: |
| 512 | Separate | 794,368 | 3.03 | 3.03 | 6.06 |
| 512 | Shared | 663,296 | 2.53 | 2.53 | 5.06 |
| 32,768 | Separate | 17,341,696 | 66.15 | 66.15 | 132.31 |
| 32,768 | Shared | 8,953,088 | 34.15 | 34.15 | 68.31 |

The table below uses the largest process peak and median rate from
three runs after three warmup updates per process. The peak includes
the host and PyTorch. Compilation and other tests ran concurrently.

| Entries | Host | Separate peak (MiB) | Shared peak (MiB) | Separate tokens/s | Shared tokens/s |
| ---: | --- | ---: | ---: | ---: | ---: |
| 512 | Bytecode | 696.0 | 693.6 | 4,794 | 5,084 |
| 512 | Native | 696.3 | 697.1 | 3,886 | 3,992 |
| 32,768 | Bytecode | 960.4 | 832.6 | 151 | 198 |
| 32,768 | Native | 967.7 | 840.8 | 158 | 200 |

At 32,768 entries this removes 32 MiB each for the weight, its
gradient and each of the two moments. At 512 entries the 2 MiB
difference fits within the variation in process memory. Sharing
leaves score and activation sizes unchanged. These short CPU runs
measure resource use on random inputs. They do not establish a
quality improvement or predict CUDA performance.

## Choose context length and batch size

A window with `GOO_CONTEXT` inputs needs one more token for the final
label. Each source with `N` IDs provides `N - GOO_CONTEXT` starts.
A full update processes `GOO_BATCH_SIZE * GOO_CONTEXT` input tokens.
The last update of a streamed file can be shorter. Timing uses the
actual number of tokens. Increasing the context adds learned positions
and makes the default attention mask grow quadratically. More rows also
increase the memory needed for activations and logits.

This example takes eight rows of 64 tokens per update and keeps a
partially consumed shuffle group in the checkpoint.

```sh
export GOO_CONTEXT=64 GOO_BATCH_SIZE=8 GOO_SAMPLER=shuffle
export GOO_CORPUS=docs/targets.md GOO_EVAL_CORPUS=docs/macros.md
GOO_STEPS=4 GOO_SAVE_STATE=windows.pt goo run workloads/byte_lm -t python
GOO_STEPS=4 GOO_RESUME=windows.pt goo run workloads/byte_lm -t native
```

On CPU with PyTorch 2.15.0 these commands gave a validation loss
of 5.517384 at step 4 and 5.147474 at step 8 over 4,868 labels.
The final state matched eight uninterrupted updates exactly.
The saved `128 × 65` shuffle view used 192 token IDs, or 1,536 bytes
of storage. The permutation and other checkpoint fields are separate.

The [Goo trainer](src/corpus.goo) uses [Python slices](../../docs/python.md#slice-python-objects)
`(sample[.., ..-1], sample[.., 1..])` for the inputs and labels.
Both views share storage with the sampled rows.

Python callers can prepare the same overlapping rows with
[`token_windows`](src/tokens.goo). Use `u8` for raw bytes or
`u16le` or `u32le` for [packed IDs](#train-on-packed-token-ids).

```python
import byte_lm

model = byte_lm.create_transformer("cpu", {"context": 3})
rows = byte_lm.token_windows(b"abcde", "u8", 256, 3, "cpu")
assert rows.tolist() == [[97, 98, 99, 100], [98, 99, 100, 101]]
inputs, labels = rows[:, :-1], rows[:, 1:]
assert byte_lm.logits(model, inputs).shape == (2, 3, 256)
assert labels[1].tolist() == [99, 100, 101]
```

A model accepts sequences from one token up to its context length.
`model_config` includes `context` when it differs from 16. The older
`sequences`, `byte_sequences` and `packed_sequences` functions retain
their 16-token inputs. [Window tests](../../tests/windows.py) compare
the trainer with independent sampling, training and validation code.
See [RFC 0181](../../rfcs/0181-training-windows.md).

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_windows -- --ignored --nocapture
```

## Choose causal attention

Try `GOO_ATTENTION=sdpa` for longer contexts. It passes a causal
flag to PyTorch's scaled dot product attention operation. Each query
can see only its own position and earlier tokens. The default
`masked` path passes an explicit upper-triangular mask to each
transformer layer. Both policies use the same initial weights,
learned positions, head count and feed-forward layers.

```sh
mkdir -p target/causal
GOO_ATTENTION=sdpa GOO_STEPS=3 GOO_CONTEXT=64 GOO_BATCH_SIZE=2 \
  GOO_SAVE_STATE=target/causal/base.pt goo run workloads/byte_lm -t python
goo run workloads/byte_lm -t native -- export_model target/causal/base.pt target/causal/model.pt
goo run workloads/byte_lm -t python -- generate target/causal/model.pt Goo
```

A Python caller with a compiled training module can select the path
on a new or loaded model.

```python
import torch
import byte_lm as lm

model = lm.create_transformer(options={"context": 256, "layers": 2})
lm.set_attention(model, "sdpa")
ids = torch.arange(256).unsqueeze(0)
assert lm.logits(model, ids).shape == (1, 256, 256)
```

Call `lm.set_attention(model, "masked")` to switch back. Set the
policy before the forward pass and leave it unchanged until backward
finishes. The [implementation](src/attention.goo) uses Goo's post-norm
layers with zero dropout. It calls each feed-forward projection,
including [low-rank adapters](#fine-tune-a-frozen-model). It bypasses
the whole encoder layer and attention module calls. Use the default
path when a project relies on custom versions or hooks on those calls.

- For an [exact restart](#resume-training), repeat the same attention
  setting. Changing backends can change floating-point rounding.
- Loading, scoring, generation and fine-tuning use the saved policy.
  The pretraining variable has no effect on those commands.
  [Standalone exports](#export-a-standalone-model) and merged adapters
  retain the policy. Use an updated reader for SDPA files. Older
  files and raw weights use `masked`.
- The alternative path avoids a Goo-created square mask. PyTorch
  chooses the attention backend, which can still use quadratic
  storage. Dense attention still requires quadratic work.

### Train with a Goo attention kernel

Use the [Goo FlashAttention example](../../examples/transformer_kernels)
with Byte LM's existing packed projection. Build both packages from
the repository root with [TileLang and PyTorch](../../docs/tilelang.md#try-it)
in the same Python environment.

```sh
goo build workloads/byte_lm
goo build examples/transformer_kernels
export PYTHONPATH="workloads/byte_lm/build:examples/transformer_kernels/build"
```

Run one update with the [Goo autograd function](../../examples/transformer_kernels/src/autograd.goo).
The compiled module includes the first-order backward pass.

```python
import torch
import byte_lm as lm
from transformer_kernels import flash_attention

device = "cuda" if torch.cuda.is_available() else "cpu"
config = dict(context=65, layers=2, width=64, heads=2)
model = lm.create_transformer(device, config)
lm.set_attention(model, "sdpa", kernel=flash_attention)
optimizer = torch.optim.AdamW(model.parameters(), lr=0.001)
ids = torch.randint(256, (2, 66), device=device)
bf16 = device == "cuda" and torch.cuda.is_bf16_supported()
loss = lm.train_adamw(model, optimizer, ids[:, :-1], ids[:, 1:], bf16)
assert loss.isfinite()
```

The optional callable receives `(query, key, value, True)` for causal
attention. Each input is a view of shape `[batch, heads, time, head_dim]`.
Return a tensor of the same shape, dtype and device with a working
backward pass. Use a stateless operation. The model and optimizer keep
the original parameters. Activation checkpointing reuses the callable
from the original forward pass.

Call `lm.set_attention(model, "sdpa")` to restore PyTorch. The override
applies to full sequences. Incremental decoding with a KV cache still
uses PyTorch. Saved settings contain `"sdpa"` only. Reattach the callable
after loading a model to continue with the same kernels. The
[training comparison](../../examples/transformer_kernels/README.md#byte-lm-measurements)
reports throughput, peak tensor memory and gradient agreement.

#### Replay a full CUDA update

For repeated fixed-size batches on a BF16-capable GPU, capture the
whole update once. Each replay runs the forward pass, backward pass
and AdamW update. This example also draws fresh random byte IDs on
the GPU. Build the two packages and set `PYTHONPATH` as above.

```python
import torch
import byte_lm as lm
from transformer_kernels import FlashAttention

torch.manual_seed(831)
batch, length = 1, 2048
config = dict(vocab_size=256, context=length, layers=4,
  width=128, heads=4, ff_width=256)
model = lm.create_transformer("cuda", config)
lm.set_loss_layout(model, "flat")
lm.set_attention(model, "sdpa", kernel=FlashAttention.apply)
optimizer = torch.optim.AdamW(model.parameters(), lr=0.001, capturable=True)

def update():
  ids = torch.randint(256, (batch, length + 1), device="cuda")
  return lm.train_adamw(model, optimizer, ids[:, :-1], ids[:, 1:], True)

stream = torch.cuda.Stream()
stream.wait_stream(torch.cuda.current_stream())
with torch.cuda.stream(stream):
  for _ in range(3):
    update()
  graph = torch.cuda.CUDAGraph()
  with torch.cuda.graph(graph, stream=stream):
    loss = update()
  for _ in range(64):
    graph.replay()
torch.cuda.current_stream().wait_stream(stream)
print(loss.item())
```

The three warm-up updates train the model and compile the kernels on
a side stream. The graph writes each new loss into the same tensor.
Read it after replay. For real data, allocate a fixed CUDA batch
before capture, use its views inside `update` and call `batch_ids.copy_(next_ids)`
on the same stream before each replay. Recapture if shapes or strides
change. To compare PyTorch's built-in attention, repeat from the same
seed with `lm.set_attention(model, "sdpa")` before warm-up.

### Measure attention memory and time

Run these checks in a fresh shell with a release compiler and PyTorch.

```sh
export GOO_DEVICE=cpu GOO_PRECISION=fp32 GOO_LOSS_LAYOUT=flat GOO_ROUNDS=3
export GOO_WIDTH=64 GOO_LAYERS=4 GOO_BATCH_SIZE=2 GOO_VOCAB_SIZE=256 GOO_STEPS=4
for length in 128 512 2048; do
  GOO_CONTEXT=$length bun scripts/benchmark_loss.ts --attention
done
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_causal_attention -- --ignored --nocapture
```

The [benchmark](../../scripts/benchmark_loss.ts) alternated both
policies on both hosts with the same seed. It used one PyTorch thread
on a shared Ryzen 9 5900X running Linux, CPython 3.14 and PyTorch
2.15.0. Each fresh process ran three warmup and four timed AdamW
updates. The table shows median throughput over three runs and
maximum resident memory for the whole process, including warmup.

| Tokens per row | Host | Masked tokens/s | SDPA tokens/s | Masked MiB RSS | SDPA MiB RSS |
| ---: | --- | ---: | ---: | ---: | ---: |
| 128 | Bytecode | 19,478 | 18,552 | 693.4 | 692.4 |
| 128 | Native | 18,124 | 20,103 | 694.7 | 692.9 |
| 512 | Bytecode | 12,433 | 12,168 | 709.9 | 704.0 |
| 512 | Native | 11,491 | 12,545 | 708.0 | 705.2 |
| 2,048 | Bytecode | 3,683 | 6,888 | 774.4 | 717.8 |
| 2,048 | Native | 3,938 | 7,009 | 783.1 | 749.8 |

At 2,048 tokens per row, masked runs ranged from 3,267 to 4,065
tokens/s across hosts. SDPA ranged from 6,715 to 7,505. The shorter
runs had overlapping ranges. Final loss for the longest case was
5.618579 with the mask and 5.618578 with SDPA. These random inputs
measure training cost. Use a [held-out corpus](#evaluate-held-out-text)
to assess predictions.

The [autograd test](../../tests/causal_attention.py) counted unique
storage saved for backward, excluding inputs and parameters. At
2,048 tokens per row both hosts went from 118.6 to 54.6 MiB. The
64 MiB difference equals four FP32 masks of 2,048 by 2,048 entries.
The test also checked suffix isolation, masked reference gradients
and exact optimizer state against a separate implementation of the
same attention operation. See [RFC 0212](../../rfcs/0212-causal-attention.md).

### Check attention on CUDA

Run these checks in a fresh shell on Linux with a CUDA build of
PyTorch, a compatible device, CPython headers and Clang with NVPTX.
The second pass requires BF16 support. The
[training test](../../tests/cuda_training.py) uses the first visible GPU.

```sh
cargo build --release --locked
export GOO_DEVICE=cuda GOO_TEST_NATIVE=1 OMP_NUM_THREADS=1 MKL_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
for precision in fp32 bf16; do
  export GOO_PRECISION=$precision
  cargo test --locked --release --test kernels --test extensions -- --ignored --nocapture --test-threads=1
  cargo test --locked --release --test python -- byte_lm_training cuda_graph_training --ignored --nocapture --test-threads=1
  cargo test --locked --release --test cuda_training -- --ignored --nocapture
  GOO_CONTEXT=512 GOO_BATCH_SIZE=4 GOO_WIDTH=128 GOO_LAYERS=4 GOO_STEPS=64 GOO_ROUNDS=3 bun scripts/benchmark_loss.ts --attention
done
```

On a shared GeForce RTX 3080 Ti with driver 620.70.06, CPython
3.14.10 and PyTorch 2.15.0, both hosts matched the independent
SDPA model on every gradient, weight and AdamW moment for three
updates with activation checkpointing, ignored labels and clipping.
Both generation paths matched 12 greedy tokens. A separate
[Python model](../causal_epoch/README.md) matched two updates
including a partial accumulation group. The kernel tests covered
four floating-point formats. The [graph tests](../../tests/replay.py)
matched eager training in ten cases per precision.

The following results use random IDs, 661,504 parameters, four heads,
a 256-token vocabulary and flat loss. Each fresh process warmed up
for three steps, then timed 64 steps including random input generation,
forward, backward and AdamW. CUDA synchronized before and after timing.
The table shows median tokens/s and the range over three processes.
Peak MiB counts memory allocated by PyTorch on the device after the
warmup reset, including the live model and optimizer. Loading a corpus,
compiling, saving and evaluating are outside the timed interval.

| Precision | Host | Masked tokens/s (range) | SDPA tokens/s (range) | Masked peak MiB | SDPA peak MiB |
| --- | --- | ---: | ---: | ---: | ---: |
| FP32 | Bytecode | 250,890 (246,834–284,192) | 342,084 (333,045–344,488) | 80.1 | 70.1 |
| FP32 | Native | 252,276 (250,502–277,665) | 293,452 (292,472–338,319) | 88.9 | 76.6 |
| BF16 | Bytecode | 215,412 (215,370–243,910) | 275,151 (261,998–300,530) | 52.1 | 48.1 |
| BF16 | Native | 223,225 (186,420–232,672) | 292,742 (268,287–295,567) | 58.9 | 53.8 |

Treat these timings as one device and shape. On this machine SDPA
used less memory in all four comparisons. BF16 saved memory but
did not consistently increase throughput.

For short 32-token runs, changing hosts after three or five steps
matched the uninterrupted seven-step checkpoint, including optimizer
state and CUDA random state. A seed alone did **not** reproduce the
longer BF16 SDPA runs. Their final losses ranged from 5.549973 to
5.550812. In a separate controlled comparison, setting
`CUBLAS_WORKSPACE_CONFIG=:4096:8` before startup and calling
`torch.use_deterministic_algorithms(True)` reproduced all 67 losses
and all 54 parameter tensors in three repeats. The training test
also compares the long deterministic runs across hosts. It uses
`flat` loss because PyTorch rejected `sequence` loss in strict
deterministic mode on this device. Check again after changing the
device, driver or PyTorch version.

## Train on independent examples

Use a Goo [collator](src/loader.goo) to train a batch of independent
token sequences with a PyTorch `DataLoader`. Right padding fills
only the unused end of each row. Causal attention cannot read future
positions. A short example cannot use a different example as context.

With the [module installed](#run-from-a-python-environment), run
this example in the same Python environment as PyTorch.

```python
from torch.utils.data import DataLoader
import torch
import byte_lm as lm

torch.manual_seed(42)
model = lm.create_model()
collate = lm.make_collator(model, pad_id=7)
rows = [[3, 4, 5, 6], [8, 7], [2, 1, 0]]
loader = DataLoader(rows, batch_size=2, collate_fn=collate, num_workers=0)
optimizer = torch.optim.AdamW(model.parameters(), lr=0.001)
for inputs, targets in loader:
  print(inputs.tolist(), targets.tolist())
  loss = lm.train_adamw(model, optimizer, inputs, targets)
  assert torch.isfinite(loss)

supervised = lm.make_supervised_collator(model)
inputs, targets = supervised([([3, 4, 5, 6], 2)])
print(inputs.tolist(), targets.tolist())
```

```text
[[3, 4, 5], [8, 7, 7]] [[4, 5, 6], [7, -100, -100]]
[[2, 1]] [[1, 0]]
[[3, 4, 5]] [[-100, 5, 6]]
```

In the first batch a real token `7` is still a valid target. Only
positions after the end of the row receive the ignored label `-100`.
In the supervised batch the first two tokens form the prompt. Its
last input predicts the first completion token, `5`. Use the number
of tokens in the prompt, counting any start token you added. Leave
at least one completion token in every example. If your tokenizer
can merge across the boundary, encode the prompt and completion
separately before combining their IDs.

- `make_collator(model, pad_id=0)` takes a batch of lists of token
  IDs. `make_supervised_collator(model, pad_id=0)` takes a list of
  pairs of the combined token list and its prompt length.
- Both factories capture only the model's vocabulary size and
  context length plus the pad ID. Use [built-in Python lists,
  tuples and integers](../../docs/python.md#receive-a-batch-and-report-a-bad-row).
  Check the [batch limits](../../packages/datasets/README.md#prepare-independent-causal-examples)
  and split long rows yourself. Invalid values raise `ValueError`.
- Both return CPU `torch.int64` inputs and targets. Move both to
  the training device together. Use `num_workers=0` because these
  Goo callbacks have no serialization contract. Inputs are copied.
  Pass existing tensors straight to the training API when possible.
- For uneven rows [micro batches](#accumulate-gradients-in-smaller-passes)
  use the number of scored tokens in the entire batch. Group rows
  of similar length to reduce work on padded positions. The caller
  owns the data loader and its progress. The CLI's saved stream
  position covers only its built-in samplers.

[Reference tests](../../tests/collation.py) run this example and
compare with separate unpadded forward passes, including the last
short batch. See [RFC 0197](../../rfcs/0197-causal-batches.md).

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_collation -- --ignored --nocapture
```

## Train on prompt and completion records

A dataset can supply a list of Python dictionaries. Select two
nonempty string fields and use a [text collator](src/loader.goo)
with `num_workers=0`. This example needs a [local installation](#run-from-a-python-environment).

```python
from torch.utils.data import DataLoader
import byte_lm as lm

model = lm.create_model()
rows = [
  {"prompt": "1+1=", "completion": "2"},
  {"prompt": "Q", "completion": "Hi"},
]
loader = DataLoader(rows, batch_size=2, collate_fn=lm.make_text_collator(model))
inputs, targets = next(iter(loader))
print(inputs.tolist())
print(targets.tolist())
```

```text
[[49, 43, 49, 61], [81, 72, 0, 0]]
[[-100, -100, -100, 50], [72, 105, -100, -100]]
```

The last input in the first row is `=`. It predicts `2`, the only
scored label in that row. The second row scores both `H` and `i`.
Use `prompt_field="question", completion_field="answer"` to select
different keys. All keys and values must be strings, including any
metadata. Keep extra metadata outside the batch if it has other types.

- Each field keeps its whitespace, spelling and UTF-8 bytes. Include
  any spaces, stop markers or newlines in the example. No special
  tokens are added. The two fields count toward one context limit.
  A row with more than `context + 1` combined IDs raises `ValueError`.
- With a [saved vocabulary](#save-the-tokenizer-with-the-checkpoint),
  the collator [encodes the fields independently](../../packages/bpe/README.md#encode-independent-pieces).
  A merge cannot change the final prompt token. To supply the original
  vocabulary for a new model, pass `vocab=vocab_bytes`. With no rules
  the model must use 256 UTF-8 byte values. Use `make_supervised_collator`
  for an external tokenizer.
- At most 2 MiB of selected UTF-8 text can enter one batch. The
  [same limits on rows and padded positions](../../packages/datasets/README.md#prepare-independent-causal-examples)
  apply. The callback retains its settings and tokenizer independently
  of the model. Both returned tensors start on the CPU.

Run a [complete training example](../learn_records/src/main.goo)
with Goo and PyTorch. A [Goo loop](../../docs/python.md#iterate-over-python-objects)
reads a batch of three records and a final batch of one directly
from a Python data loader. Each of the 64 epochs gets a fresh
iterator. The loop [unpacks](../../docs/python.md#unpack-python-iterables)
each batch with `for (inputs, labels) in loader`. It accepts a one-shot
pair and raises `ValueError` for a missing or extra field before
updating the model for that batch. After 128 AdamW updates the
example checks every generated answer including its newline.

```sh
goo run workloads/learn_records -t python
goo run workloads/learn_records -t native
```

Both hosts gave this output with PyTorch 2.15.0 on one CPU thread.

```text
completion loss 5.710779 -> 0.027657
sky: blue
grass: green
fire: red
snow: white
```

This checks memorization of the training examples. Use a separate
validation set to assess predictions on unseen records. The
[tests](../../tests/collation.py) cover Unicode, masking, field
errors and [RFC 0200](../../rfcs/0200-prompt-completion-records.md).
The example's `make_loader(rows, collate, options)` passes
[`**options`](../../docs/python.md#forward-a-python-call) to PyTorch.
For example, `{"batch_size": 2, "drop_last": False}` selects batches
of two and keeps a short final batch. The helper fixes `num_workers`
and `collate_fn`. Passing either again raises `TypeError`.

The [loader comparison](../../tests/loader_iteration.py) checks
gradients, weights and AdamW state against independent PyTorch updates
after every full and partial batch, including with byte-pair tokens.

## Train on two CPU workers

The [two-worker example](../parallel_records/src/main.goo) splits
five prompt and completion records across two processes. Each
worker keeps a full model and optimizer. Use Linux with Bun and a
PyTorch build that includes the Gloo backend. The
[launcher](../../scripts/train_parallel.ts) uses a private temporary
file for rendezvous and the loopback network interface. It needs
permission to open local sockets. No external service is required.

```sh
cargo build --release --locked
bun scripts/train_parallel.ts
bun scripts/train_parallel.ts --native
```

With CPython 3.14 and PyTorch 2.15 on CPU, both commands printed
the same report.

```text
rank 0 rows 3 labels 15 updates 128 loss 5.729567 -> 0.006941
rank 1 rows 2 labels 12 updates 128 loss 5.729567 -> 0.006941
```

The workers start with different seeds. PyTorch's
`DistributedDataParallel` copies rank zero's parameters to every
worker. Both processes check every final weight for equality and
generate all five training answers. This small run checks that
learning and synchronization work. It does not measure scaling or
accuracy on unseen records.

### Use an existing process group

A Python application can supply its own batches. Run the following
inside each worker after initializing the default CPU Gloo process
group. The caller owns the group, timeout and cleanup.

```python
import torch
from torch import distributed as dist
import byte_lm as lm

model = lm.create_model()
lm.set_attention(model, "sdpa")
lm.set_max_grad_norm(model, 0.5)
replica = lm.data_parallel(model)
optimizer = torch.optim.AdamW(replica.parameters(), lr=0.003)
rows = [{"prompt": "sky: ", "completion": "blue\n"}]
if dist.get_rank() == 0:
  rows.append({"prompt": "snow: ", "completion": "white\n"})
else:
  rows = [{"prompt": "fire: ", "completion": "red\n"}]
inputs, targets = lm.make_text_collator(model)(rows)
loss = lm.train_parallel_adamw(replica, optimizer, inputs, targets)
assert loss.isfinite() and replica.module.model is model
```

- Use the same Goo model configuration on each worker with all
  parameters trainable in FP32 on CPU. Set `bf16=True` on the update
  for BF16 autocast. Both the standard and Goo kernel architectures
  support tied embeddings, [causal attention](#choose-causal-attention)
  and [activation checkpointing](#recompute-transformer-layers-during-backward).
- Call the same number of updates in the same order on every worker.
  Use identical optimizer settings and initial states. Wrapping a
  model synchronizes weights. It leaves any preexisting optimizer
  states to the caller. Keep the architecture and group fixed.
- Assign distinct examples to workers. Local batch sizes, sequence
  lengths and [microbatch limits](#accumulate-gradients-in-smaller-passes)
  may differ. Supply nonempty CPU `int64` matrices with matching
  local input and target shapes. Use `-100` to ignore a label.
  One worker can have zero scored labels if others have some.
- Each worker multiplies its summed loss by the worker count divided
  by the global number of scored labels. The reducer averages
  gradients once, after each worker's last microbatch. This gives
  each token equal weight. [Clipping](#clip-the-global-gradient-norm)
  and the AdamW step happen after synchronization. The return value
  is the detached global mean loss on every worker.
- If a worker has invalid data or all labels are ignored globally,
  every worker gets a `ValueError` before updating. For a process
  failure or an unexpected Python exception, end the group and
  restart from a consistent state. Use finite timeouts. An interrupted
  optimizer step cannot be rolled back automatically.
- Evaluate or export the original `model` after training. Use one
  writer for a shared output file. This API leaves dataset sharding
  and checkpoint coordination to the application.

[Two-process tests](../../tests/data_parallel.py) compare unequal
batches with an independent full batch and a separate PyTorch
reduction. They check losses, all gradients, clipped norms, parameters,
optimizer state, errors and teardown. See
[RFC 0214](../../rfcs/0214-data-parallel-training.md).

### Restart on separate JSON Lines files

For local training with one file per worker, the same launcher
can coordinate input positions, reporting and checkpoint writes.
Every row contributes once per epoch. A short shard keeps its last
partial batch. After it ends, its worker participates in gradient
reduction with one ignored label until the other files also end.

This example starts from a two-step checkpoint and fine-tunes for
two epochs. It pauses after the first update and resumes on native.
Run from the repository root in a fresh shell.

```sh
cargo build --release --locked
mkdir -p target/parallel
cat >target/parallel/first.jsonl <<'JSONL'
{"prompt":"sky: ","completion":"blue\n"}
{"prompt":"grass: ","completion":"green\n"}
{"prompt":"snow: ","completion":"white\n"}
JSONL
cat >target/parallel/second.jsonl <<'JSONL'
{"prompt":"fire: ","completion":"red\n"}
JSONL
GOO_DEVICE=cpu GOO_STEPS=2 GOO_SAVE_STATE=target/parallel/base.pt \
  target/release/goo run workloads/byte_lm -t python
export GOO_EPOCHS=2 GOO_BATCH_SIZE=2 GOO_SAVE_STATE=target/parallel/state.pt
GOO_STEPS=1 bun scripts/train_parallel.ts fine_tune target/parallel/base.pt \
  target/parallel/first.jsonl target/parallel/second.jsonl target/parallel/prefix.pt
GOO_RESUME=target/parallel/state.pt bun scripts/train_parallel.ts --native \
  fine_tune target/parallel/base.pt target/parallel/first.jsonl \
  target/parallel/second.jsonl target/parallel/model.pt
```

The four records contain 21 completion labels. Worker one finishes
its only row in the first update. The next update uses the third
row from worker zero. The second epoch starts at the beginning of
each file. On the same CPU setup the two commands reported

```text
epoch 1 update 1 rows 3 tokens 15 loss 5.44486094
completed 1 updates on 3 rows and 15 labels
resuming parallel training after update 1
epoch 1 update 2 rows 1 tokens 6 loss 5.87580872
epoch 2 update 3 rows 3 tokens 15 loss 5.01119471
epoch 2 update 4 rows 1 tokens 6 loss 5.40476418
completed 4 updates on 8 rows and 42 labels
```

Both restart directions matched uninterrupted training on every
weight and AdamW moment. To use a Python application’s existing CPU
Gloo group, call the following on every rank with the same arguments
and environment. Supply one file for each rank in order.

```python
import byte_lm as lm

lm.fine_tune_parallel("target/parallel/base.pt", [
  "target/parallel/first.jsonl",
  "target/parallel/second.jsonl",
], "target/parallel/model.pt")
```

- Start with a trusted [standalone model](#export-a-standalone-model)
  or full training checkpoint. The model supplies the architecture,
  weights, attention setting and optional tokenizer. A fresh run uses
  a new AdamW optimizer and trains every parameter.
- Use distinct, seekable regular files on a shared filesystem. Follow
  the [record rules](#prepare-records-and-choose-settings) for prompt
  and completion fields. The reader accepts LF, CRLF and an unterminated
  last line. Each line can use up to 16 MiB. The selected fields can
  use up to 2 MiB per local batch. At least one file must have a row.
- `GOO_BATCH_SIZE` sets the row limit **per worker**. Use the same
  [microbatch](#accumulate-gradients-in-smaller-passes), precision,
  activation checkpointing, loss layout, gradient limit and
  [learning rate](#schedule-the-learning-rate) settings on every rank.
  `GOO_EPOCHS` is the total target, defaulting to one. `GOO_STEPS`
  optionally caps the **total** updates across epochs and restarts.
  Zero leaves that cap off.
- `GOO_SAVE_STATE` writes a distributed restart file at the end
  and optionally after every `GOO_SAVE_EVERY` updates. Keep the base,
  shards, output and state paths distinct. Rank zero replaces the
  restart file and the final standalone model separately. A later
  failure preserves the last successful write to each path.
- Point `GOO_RESUME` at the trusted distributed state. Reuse the
  same worker count, input paths, file order, data and training
  options. You can raise the limits or change the output paths and
  save interval. The reader compares resolved paths, device, inode,
  size and change and modification timestamps. It seeks to each
  worker’s next byte without replaying the prefix. Keep files stable
  during training. File metadata cannot verify content integrity.
- Use `model.pt` for generation and evaluation. Keep `state.pt`
  for parallel recovery. This workflow uses fixed record order, CPU
  FP32 or BF16 and Gloo. It has no shuffle, adapter or GPU mode.

[Restart checks](../../tests/parallel_restart.py) compare every
update with independent PyTorch and exercise empty shards, damaged
state and failed writes. See
[RFC 0216](../../rfcs/0216-parallel-record-restart.md).

## Fine-tune on JSON Lines

Use `fine_tune BASE RECORDS OUTPUT` to train on independent prompts
and answers. Start with a trusted [standalone model](#export-a-standalone-model)
or a full training checkpoint. Both start a fresh AdamW optimizer.
Keep the original state for an [exact restart](#resume-training)
of the pretraining run.

Run this small memorization check in a fresh shell with PyTorch.
The spaces after the prompts and newlines after the answers are
part of the training examples.

```sh
mkdir -p target/answers
cat >target/answers/train.jsonl <<'JSONL'
{"prompt":"sky: ","completion":"blue\n"}
{"prompt":"grass: ","completion":"green\n"}
{"prompt":"fire: ","completion":"red\n"}
{"prompt":"snow: ","completion":"white\n"}
JSONL
export GOO_DEVICE=cpu
GOO_STEPS=8 GOO_SAVE_STATE=target/answers/base.pt goo run workloads/byte_lm -t python
GOO_EPOCHS=128 GOO_BATCH_SIZE=4 goo run workloads/byte_lm -t native -- \
  fine_tune target/answers/base.pt target/answers/train.jsonl target/answers/answers.pt
GOO_STOP_ID=10 goo run workloads/byte_lm -t python -- generate target/answers/answers.pt "sky: "
```

Both CPU hosts with PyTorch 2.15.0 scored 21 answer tokens per epoch.
These are the first and last training reports and the generated line.

```text
epoch 1 updates 1 rows 4 tokens 21 completion loss 5.12694025
epoch 128 updates 128 rows 4 tokens 21 completion loss 0.01512390
{"text":"sky: blue\n","ids":[115,107,121,58,32,98,108,117,101,10]}
```

The [test](../../tests/fine_tune.py) checks the other three answers,
including the final newline. A separate PyTorch implementation also
compares every parameter after training on five uneven examples in
batches of three and two, with and without a saved tokenizer.

### Prepare records and choose settings

- Put one JSON object on each line. Both `prompt` and `completion`
  must be nonempty strings. To use other fields, set for example
  `GOO_PROMPT_FIELD=question GOO_COMPLETION_FIELD=answer`. Unselected
  metadata can have any [supported JSON value](../../docs/standard_library.md#json).
  Empty files, blank lines, malformed data and overlong rows fail.
- Use the model's saved byte-pair vocabulary or raw bytes. Fields
  are [tokenized independently](#train-on-prompt-and-completion-records).
  The CLI reads a batch at a time and reports a line or batch range
  on data errors. Each batch can contain at most 2 MiB of selected
  text and each row at most `context + 1` IDs after encoding.
- Set `GOO_EPOCHS` for complete passes over the file, starting at one
  by default. Use `GOO_BATCH_SIZE` for rows per update. The default
  is 16. The last batch can be shorter. Keep the file unchanged
  between passes. The command preserves file order. Shuffle your
  training split beforehand if needed.
- [Low-rank training](#fine-tune-a-frozen-model) freezes the base
  and tunes the feed-forward projections. Leave `GOO_LORA_RANK`
  unset to update the full model.
- The [trainer settings](#configure-training) for device, seed, FP32
  or BF16, loss layout, [micro batches](#accumulate-gradients-in-smaller-passes),
  [recomputation](#recompute-transformer-layers-during-backward),
  [gradient clipping](#clip-the-global-gradient-norm) and
  [learning rate](#schedule-the-learning-rate) apply. Updates count
  from one across all epochs. Model dimensions come from the file.
  `GOO_STEPS` and the pretraining sampler have no effect here.
- Reports give cumulative updates, rows and scored tokens in that
  epoch, and the mean training loss per scored token. Longer answers
  contribute more. These predictions come from different updates.
  [Check a separate validation file](#evaluate-completion-predictions)
  before choosing a model.
- Use three distinct paths. Only a successful final epoch with
  finite loss and parameters replaces the output. By default this
  file supports generation and further fine-tuning. For a smaller
  file, [share a compact adapter](#share-a-compact-adapter).
  The command rejects restart
  and checkpoint requests, clipped SGD and CUDA graph replay.

With the bytecode wheel installed, run
`python3 -I -m byte_lm fine_tune BASE RECORDS OUTPUT`. For custom
sampling or external tokenizers, use the [Python API](#train-on-independent-examples).
See [RFC 0202](../../rfcs/0202-supervised-fine-tuning.md) and
[the implementation](src/fine_tune.goo).

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_fine_tune -- --ignored --nocapture
```

## Evaluate completion predictions

Choose separate training, validation and test files with the same
field names. Score a fixed model with `score_records MODEL RECORDS`.
For a [fine-tuning run](#fine-tune-on-json-lines), use
`GOO_EVAL_RECORDS` for validation once per epoch. The output file
contains the **last** update by default. You can also
[select the best validation epoch](#select-the-best-fine-tuning-epoch).
Reserve the test file for final reporting.

```sh
mkdir -p target/records
printf '%s\n' '{"prompt":"x=","completion":"x"}' '{"prompt":"y=","completion":"y"}' >target/records/train.jsonl
printf '%s\n' '{"prompt":"z=","completion":"z"}' >target/records/held.jsonl
GOO_STEPS=4 GOO_SAVE_STATE=target/records/base.pt goo run workloads/byte_lm -t python
GOO_EVAL_RECORDS=target/records/held.jsonl GOO_EPOCHS=2 goo run workloads/byte_lm -t native -- \
  fine_tune target/records/base.pt target/records/train.jsonl target/records/tuned.pt
goo run workloads/byte_lm -t python -- score_records target/records/tuned.pt target/records/held.jsonl
```

This deliberately tiny check gives the model two training examples
and one new prompt. On CPU the second training loss was lower, yet
validation loss rose from 5.29 to 5.32. Reopening the saved model
gave the same final validation report.

The [installed module](#run-from-a-python-environment) also accepts
an existing model. An optional `vocab=rules` follows the same checks
as the [text collator](#train-on-prompt-and-completion-records).

```python
import byte_lm as lm

model = lm.load_model("target/records/tuned.pt")
stats = lm.evaluate_records(model, "target/records/held.jsonl", batch_size=2)
assert stats["rows"] == stats["tokens"] == stats["batches"] == 1
print(stats["correct_rows"], stats["correct_tokens"], stats["loss"])
```

- `rows` counts examples. `batches` includes any final short batch.
  `tokens` counts completion labels. `loss` is the mean cross entropy
  in natural logarithms per scored label, accumulated in double
  precision. Prompt labels and right padding are ignored.
- `correct_tokens` counts correct top predictions given the prompt
  and true preceding tokens. A tie goes to the lowest ID.
  `correct_rows` counts examples for which every supplied answer
  token was correct. Include the desired stop token in the answer.
  To check what happens after a wrong prediction, [generate](#generate-from-a-checkpoint)
  from the prompt.
- The shared [reader](src/records.goo) uses `GOO_BATCH_SIZE`,
  `GOO_PROMPT_FIELD` and `GOO_COMPLETION_FIELD` on the command line.
  In Python use `batch_size`, `prompt_field` and `completion_field`.
  Empty files and invalid records raise `ValueError`. Use a separate
  path for validation, including links.
- The [scorer](src/record_score.goo) restores each module's training
  flag and PyTorch random generators and leaves gradients intact.
  [Tests](../../tests/record_score.py) compare independent unpadded
  predictions and every parameter after training with and without
  validation. See [RFC 0203](../../rfcs/0203-completion-evaluation.md).

### Select the best fine-tuning epoch

To publish the model with the lowest validation loss, set
`GOO_SELECT_EPOCH=best`. Reuse the files from the preceding example.

```sh
GOO_SELECT_EPOCH=best GOO_EVAL_RECORDS=target/records/held.jsonl GOO_EPOCHS=2 \
  goo run workloads/byte_lm -t native -- \
  fine_tune target/records/base.pt target/records/train.jsonl target/records/chosen.pt
goo run workloads/byte_lm -t python -- score_records target/records/chosen.pt target/records/held.jsonl
```

Here the trainer reported `selected epoch 1`. The score of the
published model was 5.2867, compared with 5.3210 at epoch 2.
The one-row validation set illustrates the selection rule.

- `last` (the default) publishes the final epoch. `best` requires a
  distinct `GOO_EVAL_RECORDS` file. Each completed epoch competes on
  its full-precision completion loss. The earliest minimum wins.
  Training still runs every epoch.
- Each improvement writes a private standalone model beside the
  destination. Allow disk space for one additional model and memory
  for a CPU copy while saving. A later error cancels publication.
  The destination changes only after the entire run succeeds.
- The [standalone model](#export-a-standalone-model) includes any
  saved tokenizer and can start another fine-tuning run with a new
  optimizer. [`GOO_BEST_STATE`](#save-the-best-validation-checkpoint)
  is for pretraining with resumable optimizer and data state.

The [selection tests](../../tests/epoch_selection.py) compare separate
runs stopped at each epoch, including ties, tiny score differences and
late failures. See [RFC 0206](../../rfcs/0206-fine-tuning-epoch-selection.md).

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_epoch_selection -- --ignored --nocapture
```

### Compare predictions on unseen letter pairs

The [comparison](../../scripts/compare_completions.ts) asks the model
to copy a pair of letters, for example `copy ac: ` → `ac\n`.
Among all 64 ordered pairs from `a` through `h`, 32 appear only in
training, 16 only in validation and 16 only in testing. Each split
uses each letter equally often in each position. Each test has 48
labels including newlines.

```sh
cargo build --release --locked
GOO_HOST=python bun scripts/compare_completions.ts
GOO_HOST=native bun scripts/compare_completions.ts
```

The model uses two layers with the default width and context. Run
eight updates on the embedded corpus, then 128 AdamW updates on the
32 training pairs, one batch per epoch. Keep that update count fixed
for each seed. These FP32 results matched on both Linux CPU hosts
with PyTorch 2.15.0 and CPython 3.14. The initial model scored zero
correct test tokens for each seed.

| Seed | Initial test loss | Final validation loss | Final test loss | Correct test tokens | Correct test rows |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 7 | 5.10486 | 0.02798 | 0.04305 | 47/48 | 15/16 |
| 42 | 5.18619 | 0.01829 | 0.01875 | 48/48 | 16/16 |
| 123 | 5.61051 | 0.01642 | 0.01629 | 48/48 | 16/16 |

Run `GOO_HOST=python bun scripts/compare_completions.ts --select` or
set `GOO_HOST=native` to compare both publication policies. For all
three seeds the validation minimum fell at epoch 128. The two
policies gave identical training logs before the selection message,
and the published models gave identical test scores.

The model learned this small copying task with one fixed prompt
format. All seeds predicted every validation token, yet one missed
a test token. This experiment gives no estimate of performance on
longer sequences or natural-language instructions.

## Fine-tune a frozen model

Start with [a checkpoint and two record files](#evaluate-completion-predictions).
Set `GOO_LORA_RANK` to a positive integer to train two small matrices
for each feed-forward projection in each layer. Full training remains
the default. Use a separate test file to decide whether the accuracy
is sufficient for your project.

```sh
GOO_LORA_RANK=4 GOO_LORA_ALPHA=8 GOO_EPOCHS=3 \
  GOO_EVAL_RECORDS=target/records/held.jsonl GOO_SELECT_EPOCH=best \
  goo run workloads/byte_lm -t native -- \
  fine_tune target/records/base.pt target/records/train.jsonl target/records/merged.pt
goo run workloads/byte_lm -t python -- score_records target/records/merged.pt target/records/held.jsonl
```

The [adapter](src/adapters.goo) freezes every original parameter,
including embeddings and attention. For each `linear1` and `linear2`,
it learns a down projection `A` and an up projection `B`. Training adds
`B(A(x)) * scale` to the output. The down projection starts random.
The up projection starts at zero, so the model begins with the base
predictions. AdamW and gradient clipping see only these new tensors.

- Choose a rank up to the smaller of `width` and `ff_width`. The rank
  defaults to zero for full tuning. For a positive rank, the scale
  is `GOO_LORA_ALPHA / GOO_LORA_RANK`. Alpha defaults to the rank.
  The scale must be positive and finite.
- [Validation](#select-the-best-fine-tuning-epoch) and publication use
  merged FP32 weights `W + (B @ A) * scale`. Separate products during
  training may round differently. The trainer restores the frozen
  weights between epochs. The input file stays unchanged.
- With `GOO_LORA_OUTPUT=merged` (the default), open the output
  with `load_model`, `score_records` or `generate`.
  The file is a complete [standalone model](#export-a-standalone-model).
  Further fine-tuning starts with a fresh optimizer and, when enabled,
  new factors.

### Measure optimizer state and accuracy

The trainable count is `2 * layers * rank * (width + ff_width)`.
With two layers, width 32 and feed-forward width 64, the
[CPU test](../../tests/low_rank.py) measured the following after
one AdamW update. The byte model has 34,304 original parameters.

| Mode | Trainable values | AdamW tensor bytes |
| --- | ---: | ---: |
| Full | 34,304 | 274,552 |
| Rank 4 | 1,536 | 12,320 |

The byte counts include both FP32 moments and the step counters.
The base model, activations, gradients and temporary merged weights
take additional memory. High ranks can increase the total cost.

Run these checks on a Linux CPU with PyTorch. Set `GOO_HOST=native`
to repeat either experiment on the native host.

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_low_rank -- --ignored --nocapture
cargo build --release --locked
GOO_HOST=python bun scripts/compare_completions.ts --rank=4
GOO_HOST=python bun scripts/compare_completions.ts --rank=4 --shift
```

The first run repeats the [copying task](#compare-predictions-on-unseen-letter-pairs)
after eight pretraining updates. The second trains the full model to
copy the 32 training pairs for 128 updates first. It then asks for
the next letter in each position, wrapping `h` to `a`. For example,
`next ah: ` should give `ba\n`. Both tasks keep the same disjoint
prompt pairs. Each comparison starts both methods from the same
weights and uses 128 updates with the default learning rate and
scale one. Both hosts agreed with CPython 3.14 and PyTorch 2.15.0.

| Task | Seed | Full test loss | Rank 4 test loss | Full exact rows | Rank 4 exact rows |
| --- | ---: | ---: | ---: | ---: | ---: |
| Copy | 7 | 0.04305 | 3.85568 | 15/16 | 0/16 |
| Copy | 42 | 0.01875 | 3.91924 | 16/16 | 1/16 |
| Copy | 123 | 0.01629 | 3.91674 | 16/16 | 0/16 |
| Shift after copying | 7 | 0.00718 | 0.31006 | 16/16 | 13/16 |
| Shift after copying | 42 | 0.00636 | 0.22182 | 16/16 | 14/16 |
| Shift after copying | 123 | 0.00587 | 0.12583 | 16/16 | 16/16 |

Full training gave lower loss in all six runs. Rank 4 did better
on the second experiment, which changed both the base and the task.
These small examples give no guarantee for a particular pretrained
model. See [RFC 0208](../../rfcs/0208-low-rank-fine-tuning.md).

### Share a compact adapter

When the recipient already has the base model, send just the learned
factors. Set `GOO_LORA_OUTPUT=adapter` and a positive rank. Reuse the
[record files](#evaluate-completion-predictions) and a trusted base.
Keep the exact base file for as long as you need its adapters.

```sh
GOO_LORA_RANK=4 GOO_LORA_OUTPUT=adapter GOO_EPOCHS=3 \
  goo run workloads/byte_lm -t native -- \
  fine_tune target/records/base.pt target/records/train.jsonl target/records/adapter.pt
goo run workloads/byte_lm -t python -- merge_adapter \
  target/records/base.pt target/records/adapter.pt target/records/export.pt
goo run workloads/byte_lm -t native -- score_records target/records/export.pt target/records/held.jsonl
```

`merge_adapter` produces an ordinary [standalone model](#export-a-standalone-model)
that works without either input. Use distinct paths. Both commands
publish the output by atomic replacement after all checks succeed.
With [best-epoch selection](#select-the-best-fine-tuning-epoch), the
adapter stores the factors from the epoch with the lowest validation
loss. Use the same device and numerical settings for exact comparisons.

A Python client can skip the export and merge in memory.

```python
from byte_lm import load_adapted_model

model = load_adapted_model("target/records/base.pt", "target/records/adapter.pt")
assert not model.training
```

The loader returns a fresh model in evaluation mode on `device="cpu"`
by default. The model retains its tokenizer and any tied weights.
Its parameters support further training. A mismatched base or invalid
factor raises `ValueError`. File and PyTorch errors propagate.

- Give the recipient a byte-for-byte copy of the base. A rename works.
  Resaving the same weights can change the file. Consider using a
  standalone base for both training and distribution to avoid
  transferring optimizer state.
- Use trusted, stable inputs. The [implementation](src/adapter_files.goo)
  reads the entire base once more to compare a SHA-256 digest.
  This detects an incorrect base. It cannot authenticate either file.
- An adapter holds FP32 factors, their rank and scale, format metadata
  and the base digest. It has no tokenizer, optimizer or base tensors.
  Only a complete model can run generation.

The [CPU test](../../tests/adapter_files.py) compared every weight,
logits and generated bytes with `GOO_LORA_OUTPUT=merged`. Results
agreed across both hosts under CPython 3.14 and PyTorch 2.15.0.
File sizes include serialization overhead. The adapter column excludes
the base that the recipient already has.

| Layers | Width | Rank | Standalone bytes | Adapter bytes |
| ---: | ---: | ---: | ---: | ---: |
| 2 | 32 | 4 | 144,861 | 9,251 |
| 4 | 128 | 3 | 2,274,457 | 41,521 |

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_adapter_files -- --ignored --nocapture
```

See [RFC 0210](../../rfcs/0210-adapter-files.md) for the file format.

## Accumulate gradients in smaller passes

Keep the number of examples per optimizer update and set
`GOO_MICRO_BATCH_SIZE` to the maximum rows to process at once.
For example, each update below selects ten rows of 32 tokens,
then runs forward and backward on four rows, four rows and two
rows. It updates weights once, after all three backward passes.

```sh
export GOO_BATCH_SIZE=10 GOO_CONTEXT=32 GOO_MICRO_BATCH_SIZE=4
export GOO_CORPUS=docs/targets.md GOO_EVAL_CORPUS=docs/macros.md
GOO_STEPS=3 GOO_SAVE_STATE=small.pt goo run workloads/byte_lm -t python
GOO_STEPS=2 GOO_RESUME=small.pt goo run workloads/byte_lm -t native
```

The second run starts from step 3. On CPU, the step 5 model and
optimizer state matched an uninterrupted run with the same limit.
The validation loss at step 5 was 5.418118 over 4,868 labels.
Keep the same limit on restart. An omitted limit and one equal to the
batch size are equivalent. Splitting changes floating-point reduction
order and can affect later weights.

[The training pass](src/accumulation.goo) divides each piece's summed
loss by the number of valid labels in the entire sampled batch.
The last two rows in this example get 20% of the weight. A short batch
at the end of a file uses its actual size. AdamW steps once. For
clipped SGD, clipping happens once on the accumulated gradient.
The fixed probe and the trainer's validation passes use the same
row limit. Sampling, reporting and periodic saves keep counting full
optimizer steps. The full input batch and the parameters, gradients
and optimizer still have to fit in memory.

From a Python client, the limit applies to the training functions for
this model. Set it to zero to remove it. `loss_for` and `logits` still
process their entire input. Use `evaluate_batched` to choose a separate
limit for a direct evaluation call.

```python
import torch
import byte_lm

model = byte_lm.create_model("cpu")
optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
rows = byte_lm.byte_sequences(bytes(range(26)), "cpu")
byte_lm.set_micro_batch_size(model, rows=4)
loss = byte_lm.train_step(model, optimizer, inputs=rows[:, :-1], targets=rows[:, 1:])
assert loss.ndim == 0 and not loss.requires_grad
assert all(state["step"].item() == 1 for state in optimizer.state.values())
byte_lm.set_micro_batch_size(model, 0)
```

For Python batches with masked labels, use the PyTorch ignored index
`-100`. Masked labels contribute neither loss nor weight. A batch
with no valid labels has a NaN mean. The trainer itself samples valid
token IDs. [Reference tests](../../tests/accumulation.py) cover
unequal pieces, clearing gradients on the next call after a failure,
both layouts, model variants, optimizers and precisions.
See [RFC 0182](../../rfcs/0182-gradient-accumulation.md).

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_accumulation -- --ignored --nocapture
```

### Measure microbatch memory

Use [the same benchmark](../../scripts/benchmark_loss.ts) with
`--micro-batches`. It compares the full batch with a smaller row
limit, alternating the order in fresh processes. Each update includes
sampling, a forward and backward pass per piece, and the optimizer.
The measured interval starts after three warmup updates. Peak resident
memory covers the entire process, including warmup and PyTorch.

```sh
export GOO_DEVICE=cpu GOO_PRECISION=fp32 GOO_LOSS_LAYOUT=flat GOO_ROUNDS=5
export GOO_BATCH_SIZE=16 GOO_CONTEXT=64 GOO_MICRO_BATCH_SIZE=4
GOO_VOCAB_SIZE=32768 GOO_STEPS=8 bun scripts/benchmark_loss.ts --micro-batches
GOO_VOCAB_SIZE=256 GOO_STEPS=128 bun scripts/benchmark_loss.ts --micro-batches
```

On a Ryzen 9 5900X with one PyTorch thread, CPython 3.14 and
PyTorch 2.15.0, each update processed 1,024 input tokens. The table
reports median throughput, its range and the highest RSS over five
processes for each combination.

| Vocabulary | Host | Rows per forward | Median tokens/s | Range | Peak RSS |
| ---: | --- | ---: | ---: | ---: | ---: |
| 32,768 | Bytecode | 16 | 1,390 | 1,356–1,430 | 1,039.2 MiB |
| 32,768 | Bytecode | 4 | 1,411 | 1,269–1,434 | 756.9 MiB |
| 32,768 | Native | 16 | 1,428 | 1,378–1,452 | 1,169.5 MiB |
| 32,768 | Native | 4 | 1,378 | 1,347–1,427 | 791.9 MiB |
| 256 | Bytecode | 16 | 103,478 | 92,982–103,888 | 690.8 MiB |
| 256 | Bytecode | 4 | 73,381 | 66,809–84,254 | 688.2 MiB |
| 256 | Native | 16 | 82,229 | 76,014–87,600 | 692.7 MiB |
| 256 | Native | 4 | 72,673 | 62,585–77,233 | 698.6 MiB |

At 32,768 classes, four rows reduced a single FP32 score tensor from
128 MiB to 32 MiB. Peak RSS fell by 282.3 MiB on bytecode and
377.6 MiB on native. The throughput ranges overlap. With 256 classes
the full score tensor takes 1 MiB. The smaller passes had lower median
throughput and little effect on memory. Start with the full batch when
it fits. Measure on the intended device before choosing a smaller
limit. These measurements used CPU only.

## Recompute transformer layers during backward

Enable activation checkpointing when saving every layer's intermediate
tensors leaves too little memory for the next update. This works with
[micro batches](#accumulate-gradients-in-smaller-passes). A micro batch
reduces the number of rows processed at once. Activation checkpointing
keeps fewer intermediate tensors between the forward and backward
passes. Each layer can run again during backward.

```sh
mkdir -p target/recompute
export GOO_DEVICE=cpu GOO_LAYERS=4 GOO_CONTEXT=32 GOO_WIDTH=64
export GOO_ACTIVATION_CHECKPOINTING=1 GOO_STEPS=3
GOO_SAVE_STATE=target/recompute/state.pt goo run workloads/byte_lm -t python
GOO_RESUME=target/recompute/state.pt goo run workloads/byte_lm -t native
```

This option is independent of checkpoint files. You can enable it
without saving a file. If you resume training, keep the same setting.
Use `GOO_CUDA_GRAPH=0`. Graph capture with recomputation is unsupported.

For an existing model in Python, call
`byte_lm.set_activation_checkpointing(model, True)` before the next
forward pass. Set it to `False` to disable it. The setting applies
only to that model in training mode with gradients enabled. Inference
loads start with it off. Keep the model, input tensors and training
mode unchanged until backward finishes. Layer hooks can run twice.

The [implementation](src/recompute.goo) passes each layer or its
SDPA callback to PyTorch's non-reentrant checkpoint function.
It leaves the embedding,
normalization after the last layer, output projection and optimizer
outside that function. Weights, parameter gradients, optimizer state
and the full vocabulary logits still need room. See
[RFC 0198](../../rfcs/0198-activation-checkpointing.md).

### Measure activation memory and time

In a fresh shell with a release compiler and PyTorch, compare the
same seed and model with both policies. The [benchmark](../../scripts/benchmark_loss.ts)
runs three warmup updates in each fresh process. It alternates case
order and checks that the final CPU loss agrees.

```sh
export GOO_DEVICE=cpu GOO_PRECISION=fp32 GOO_LOSS_LAYOUT=flat GOO_ROUNDS=3
export GOO_VOCAB_SIZE=256 GOO_BATCH_SIZE=8
GOO_LAYERS=6 GOO_CONTEXT=128 GOO_WIDTH=128 GOO_STEPS=8 bun scripts/benchmark_loss.ts --recompute
GOO_LAYERS=12 GOO_CONTEXT=256 GOO_WIDTH=256 GOO_STEPS=4 bun scripts/benchmark_loss.ts --recompute
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_recomputation -- --ignored --nocapture
```

These CPU results used a shared Linux Ryzen 9 5900X with one PyTorch
thread, PyTorch 2.15.0 and CPython 3.14. RSS is the maximum resident
memory of the entire process, including warmup. Throughput uses the
median time after warmup. All cases for each model ended at the same
loss. The timing varies with host load.

| Layers | Host | Retain MiB RSS | Recompute MiB RSS | Retain tokens/s | Recompute tokens/s |
| ---: | --- | ---: | ---: | ---: | ---: |
| 6 | Bytecode | 734.0 | 705.2 | 6,097 | 4,132 |
| 6 | Native | 735.8 | 714.5 | 5,419 | 4,449 |
| 12 | Bytecode | 1,084.4 | 808.3 | 1,116 | 802 |
| 12 | Native | 1,088.6 | 839.1 | 999 | 834 |

The [autograd check](../../tests/recompute.py) counts unique underlying
storage retained for backward, excluding the inputs and parameters.
For the six-layer model it fell from 38.6 to 5.0 MiB on both hosts.
This measures only the tensors saved by autograd. PyTorch's allocator
and other live tensors also affect process memory. Start with the
default when memory permits and measure on the intended device.

## Clip the global gradient norm

Set `GOO_MAX_GRAD_NORM` to a positive, finite number to limit the L2
norm of the full batch gradient. Use the same setting on restart.
Zero disables the limit. Try the following on a CPU host.

```sh
GOO_MAX_GRAD_NORM=0.5 GOO_MICRO_BATCH_SIZE=3 GOO_STEPS=5 GOO_SAVE_STATE=clip.pt goo run workloads/byte_lm -t python
GOO_MAX_GRAD_NORM=0.5 GOO_MICRO_BATCH_SIZE=3 GOO_STEPS=2 GOO_RESUME=clip.pt goo run workloads/byte_lm -t native
```

At each loss report, `gradient norm` shows the value **before**
clipping. The trainer calls PyTorch's `clip_grad_norm_` once after
all microbatches have contributed. A shared parameter counts once.
The same option is available to clients of the installed module.

```python
import torch
import byte_lm

torch.manual_seed(42)
model = byte_lm.create_transformer(options={"tie_embeddings": True})
optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
byte_lm.set_micro_batch_size(model, 3)
byte_lm.set_max_grad_norm(model, 0.5)
assert byte_lm.last_grad_norm(model) is None
rows = torch.arange(40).reshape(5, 8)
loss = byte_lm.train_step(model, optimizer, rows[:, :-1], rows[:, 1:])
before = byte_lm.last_grad_norm(model)
assert loss.isfinite() and before.isfinite() and not before.requires_grad
after = torch.cat([p.grad.flatten() for p in model.parameters()]).norm()
assert after <= 0.50001
```

Use a float for the setter. `0.0` disables clipping and clears the
report. A negative or nonfinite limit raises `ValueError` and leaves
the old setting intact. `last_grad_norm` returns a detached tensor or
`None` while there is no measurement. Evaluation preserves the report.

With an optimizer, the norm covers parameters with gradients in its
parameter groups. Both Goo SGD paths use the model's parameters and
still clamp individual components to `[-1, 1]` during the update.
Gradient clipping alone does not bound an AdamW update. A nonfinite
norm raises before the optimizer or kernel changes any weights.
The finite check may synchronize a GPU, so use `GOO_CUDA_GRAPH=0`.
See [RFC 0193](../../rfcs/0193-gradient-norm-clipping.md) and the
[PyTorch comparisons](../../tests/gradient_norm.py).

### Compare gradient limits on held-out text

Run in a fresh shell with one PyTorch thread. Use the same data and
model as the [schedule comparison](#compare-schedules-on-held-out-text).

```sh
mkdir -p target/rates
git show f97736c:docs/targets.md > target/rates/train.md
git show f97736c:docs/macros.md > target/rates/held_out.md
goo build workloads/byte_lm -t native -o target/rates/trainer
export GOO_CORPUS=target/rates/train.md GOO_EVAL_CORPUS=target/rates/held_out.md
export GOO_DEVICE=cpu GOO_STEPS=128 GOO_EVAL_EVERY=0 GOO_LOSS_LAYOUT=flat
export GOO_LAYERS=2 GOO_WIDTH=64 GOO_HEADS=4 GOO_FF_WIDTH=256
export GOO_BATCH_SIZE=16 GOO_CONTEXT=64 GOO_LEARNING_RATE=0.003 GOO_TIMING=1
for seed in 42 43 44; do
  for limit in 0 0.5; do
    GOO_SEED="$seed" GOO_MAX_GRAD_NORM="$limit" target/rates/trainer
  done
done
```

After 128 updates, each run scored 4,868 held-out predictions in
nats per byte. A separate bytecode check recorded all 128 norms and
reproduced the native loss to the six places shown.

| Seed | No limit | Limit 0.5 | Updates above 0.5 in the limited run |
| ---: | ---: | ---: | ---: |
| 42 | 3.073522 | 3.081549 | 21 |
| 43 | 3.069122 | 3.074241 | 16 |
| 44 | 3.062272 | 3.062218 | 23 |

Every limited run exceeded 0.5 for at least its first 12 updates.
The limit gave slightly higher loss twice. On a Ryzen 9 5900X with
PyTorch 2.15.0 and CPython 3.14, median training time was 4.058 s
without a limit and 4.048 s with one. Concurrent test activity and
the spread across seeds make that timing difference inconclusive.
Keep the default disabled unless the training run calls for a limit.

## Schedule the learning rate

Use a fixed rate by setting `GOO_LEARNING_RATE` alone. For longer
runs, decide how many optimizer updates to spend on warmup and when
to reach the minimum rate. Set the schedule once and keep it on
restart. The example below warms up through step 4 and reaches the
minimum at step 12.

```sh
export GOO_LEARNING_RATE=0.002 GOO_WARMUP_STEPS=4
export GOO_DECAY_END=12 GOO_MIN_LEARNING_RATE=0.0002
GOO_STEPS=3 GOO_SAVE_STATE=warm.pt goo run workloads/byte_lm -t python
GOO_STEPS=9 GOO_RESUME=warm.pt goo run workloads/byte_lm -t native
```

The first command saves step 3 at `0.0015`. The second uses `0.002`
for step 4, `0.0011` for step 8 and `0.0002` for step 12.
Each [accumulated batch](#accumulate-gradients-in-smaller-passes)
advances the schedule once, even with a short final piece. Periodic
reports and the final step include a custom rate. Preview any step
from Python without reading the environment or creating a model.

```python
from byte_lm import learning_rate

settings = dict(peak=0.002, warmup_steps=4, decay_end=12, minimum=0.0002)
rates = [learning_rate(step, **settings) for step in (1, 3, 4, 8, 12, 13)]
assert [round(rate, 7) for rate in rates] == [0.0005, 0.0015, 0.002, 0.0011, 0.0002, 0.0002]
```

With no warmup, update 1 uses the peak. With no decay, the peak
continues after warmup. A nonzero `GOO_DECAY_END` must exceed both
1 and the warmup count. Both settings take whole decimal numbers up
to 2,147,483,647. The floor holds after the end. At zero, AdamW
still updates its moments and step counter. Choose a positive floor
to keep changing the weights. [CUDA graph replay](#replay-training-on-cuda)
supports only fixed rates. See [RFC 0185](../../rfcs/0185-learning-rate-schedules.md)
for the formula.

### Compare schedules on held-out text

Here is a short CPU comparison on two documents from the repository.
Use a fresh shell with the default settings. The training file has
28,713 bytes. The second file provides 4,868 held-out predictions.

```sh
mkdir -p target/rates
git show f97736c:docs/targets.md > target/rates/train.md
git show f97736c:docs/macros.md > target/rates/held_out.md
goo build workloads/byte_lm -t native -o target/rates/trainer
export GOO_CORPUS=target/rates/train.md GOO_EVAL_CORPUS=target/rates/held_out.md
export GOO_DEVICE=cpu GOO_STEPS=128 GOO_EVAL_EVERY=32 GOO_LOSS_LAYOUT=flat
export GOO_LAYERS=2 GOO_WIDTH=64 GOO_HEADS=4 GOO_FF_WIDTH=256
export GOO_BATCH_SIZE=16 GOO_CONTEXT=64 GOO_LEARNING_RATE=0.003
for seed in 42 43 44; do
  GOO_SEED="$seed" target/rates/trainer
  GOO_SEED="$seed" GOO_WARMUP_STEPS=12 GOO_DECAY_END=128 \
    GOO_MIN_LEARNING_RATE=0.0003 target/rates/trainer
done
```

On a Ryzen 9 5900X, one PyTorch thread, CPython 3.14 and PyTorch
2.15.0, each pair trained on the same 131,072 sampled token positions.
These are the mean held-out losses in nats per byte after update 128.

| Seed | Fixed | Warmup and cosine |
| ---: | ---: | ---: |
| 42 | 3.073522 | 3.052671 |
| 43 | 3.069122 | 3.096849 |
| 44 | 3.062272 | 3.089409 |

The scheduled run improved validation loss for one of three seeds.
Keep the fixed rate for the baseline and compare on the intended
corpus and training budget before changing it. The
[reference tests](../../tests/learning_rate.py) compare rates,
per-piece losses, accumulated gradients, both optimizer updates and
cross-host restarts independently of the validation result.

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_learning_rate -- --ignored --nocapture
```

## Repeat a training run on one device

Set `GOO_DETERMINISTIC=1` for single-process training or `fine_tune`.
This turns on strict PyTorch algorithms for the duration of the
command. It can slow training or cause an unsupported operation to
raise an error. A seed still controls input draws and initialization.
Keep all the [restart settings](#resume-training), the GPU, the driver,
the PyTorch build and the data unchanged between runs.

On CUDA, set the workspace before starting Python or the native host.
This example uses a fixed project document and BF16 on a supported GPU.
Run from the repository root in a fresh shell.

```sh
cargo build --release --locked
mkdir -p target/repeat
git show f97736c:docs/targets.md > target/repeat/train.md
target/release/goo build workloads/byte_lm -t python -o target/repeat/byte_lm.pyc
target/release/goo build workloads/byte_lm -t native -o target/repeat/trainer
export CUBLAS_WORKSPACE_CONFIG=:4096:8 GOO_DEVICE=cuda GOO_DETERMINISTIC=1
export GOO_SEED=42 GOO_ATTENTION=sdpa GOO_PRECISION=bf16 GOO_CORPUS=target/repeat/train.md
export GOO_CONTEXT=512 GOO_BATCH_SIZE=4 GOO_LAYERS=4 GOO_WIDTH=128
GOO_SAVE_STATE=target/repeat/run.pt GOO_STEPS=23 python3 -I target/repeat/byte_lm.pyc
GOO_RESUME=target/repeat/run.pt GOO_STEPS=44 target/repeat/trainer
```

- Strict CUDA training uses `GOO_LOSS_LAYOUT=flat` automatically.
  An explicit `sequence` choice fails before training. On the test
  GPU the sequence cross-entropy reduction failed the PyTorch check.
  The CPU retains the default sequence layout and accepts either.
- Strict [training state](src/checkpoint.goo) records the policy and,
  on CUDA, the cuBLAS workspace string. Keep them on resume, even
  after switching hosts. Ordinary checkpoints keep their existing
  format. Inference and standalone weights are independent of this
  setting.
- The [training scope](../../packages/tensors/src/algorithms.goo) restores the previous
  enabled and warning flags on exit. PyTorch's flags are process-wide.
  Use a dedicated training process. Imported Goo library functions
  leave the policy to the Python caller. Custom kernels have to be
  checked independently.

The [CPU tests](../../tests/deterministic.py) cover restarts, partial
saves, best validation files, fine-tuning and exceptional exits.
The [CUDA tests](../../tests/cuda_training.py) compare every saved
field with an uninterrupted 67-step run. Both 23 + 44 and 35 + 32
matched across hosts with strict BF16 SDPA on the
[test GPU](#check-attention-on-cuda). A workspace mismatch preserved
the old file.

### Measure the cost

With the builds and environment above, time the full update loop.
These commands launch fresh processes and include the first update
and progress reports in the timing. The trainer synchronizes at
the end. The input file, compiler startup, first probe and final
probe are outside the measured interval.

```sh
export GOO_LOSS_LAYOUT=flat GOO_STEPS=128 GOO_TIMING=1
export OMP_NUM_THREADS=1 MKL_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
for mode in 0 1 1 0 0 1; do
  GOO_DETERMINISTIC=$mode python3 -I target/repeat/byte_lm.pyc
  GOO_DETERMINISTIC=$mode target/repeat/trainer
done
```

Median tokens/s and ranges over three processes per case on the
shared RTX 3080 Ti were as follows.

| Host | Ordinary tokens/s (range) | Strict tokens/s (range) |
| --- | ---: | ---: |
| Bytecode | 221,128 (209,650–222,332) | 184,732 (180,840–190,455) |
| Native | 205,069 (202,213–207,503) | 181,700 (174,518–193,487) |

All six strict runs ended at 2.6019 on the fixed probe. The ordinary
runs ended between 2.6016 and 2.6026. The timing cost applies to this
shape and software stack. See [RFC 0221](../../rfcs/0221-deterministic-training.md).

## Resume training

Use `GOO_SAVE_STATE` to continue a run later. These commands use the
embedded corpus, CPU and the default seed. They switch hosts in the
middle of a shuffled group. Use the same Python environment for both.

```sh
GOO_SAMPLER=shuffle GOO_STEPS=5 GOO_SAVE_EVERY=2 GOO_SAVE_STATE=run.pt goo run workloads/byte_lm -t python
GOO_SAMPLER=shuffle GOO_STEPS=11 GOO_RESUME=run.pt GOO_SAVE_STATE=run.pt GOO_CHECKPOINT=weights.pt goo run workloads/byte_lm -t native
```

The first run saves steps 2, 4 and 5. The second starts at step 6 and
ends at 16. It keeps the original loss probe. A CPU run printed the
following second report.

```text
resuming training from step 5
step 16  training loss 3.4551
cpu  fixed batch loss 5.0162 -> 3.2718
saved training state at step 16
```

The restart file includes the model, AdamW state if applicable, global
step, generators, probe and sampler progress. Streaming restores the
[reader position and buffered data](src/cursor.goo) without replaying
earlier minibatches. Shuffling keeps any unfinished group. Random
sampling loads the corpus into memory again. A restart file can
contain private training examples. Keep it with the data and
[load only trusted files](https://docs.pytorch.org/docs/2.15/generated/torch.load.html).
Goo requests `weights_only=True` for the full training dictionary.

Keep the model variant, [dimensions](#choose-transformer-dimensions),
context length, batch size, [microbatch size](#accumulate-gradients-in-smaller-passes),
vocabulary, [attention mode](#choose-causal-attention), loss layout,
optimizer, gradient norm limit, precision, device,
[determinism settings](#repeat-a-training-run-on-one-device),
activation checkpointing, CUDA graph setting, seed, sampler, shuffle group size and data unchanged.
Changing just the number of attention heads can change predictions
even when all weight shapes still match. The restart check compares
the resolved settings before loading weights.
For a file, Goo checks
its resolved path, size and modification time along with the selected
format and JSON field. This check cannot detect all content changes.
You can change `GOO_CHUNK_CHARS`, timing, save interval and destinations.
Use compatible PyTorch and Python versions. CUDA graph replay starts
with a fresh warmup on each invocation.

Use a positive `GOO_SAVE_EVERY` with `GOO_SAVE_STATE` to keep progress
during a long run. The interval follows the global step number. If a
run stops during update 5 with an interval of 2, resume from step 4.
Intermediate saves count toward training time. The final save happens
after timing. Use `GOO_RESUME` alone to leave the source file in place.
To advance that file, give `GOO_SAVE_STATE` the same path. Keep the
weights file and the corpus separate from the training state.

Each [save](src/checkpoint.goo) writes a temporary file under the
destination directory and replaces the target after serialization.
The directory must already exist. On Linux the new files are readable
and writable by the owner only. Each file is replaced independently.
See [RFC 0171](../../rfcs/0171-training-state.md) for the format and
[the restart tests](../../tests/resume.py) for failure scenarios.

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_resume -- --ignored --nocapture
```

## Save the best validation checkpoint

Use `GOO_BEST_STATE` with [validation data](#evaluate-held-out-text)
to keep the full restart state from the lowest validation loss. Use
`GOO_SAVE_STATE` for the latest update. Both files can resume training
or [generate predictions](#generate-from-a-checkpoint). Try the
following in a fresh shell on a CPU host with PyTorch.

```sh
mkdir -p target/selection
printf 'the sun sets over a quiet sea.\n' > target/selection/held_out.txt
export GOO_DEVICE=cpu GOO_EVAL_CORPUS=target/selection/held_out.txt
export GOO_EVAL_EVERY=4 GOO_BEST_STATE=target/selection/best.pt
export GOO_SAVE_STATE=target/selection/latest.pt
GOO_STEPS=8 goo run workloads/byte_lm -t python
GOO_STEPS=4 GOO_RESUME="$GOO_SAVE_STATE" goo run workloads/byte_lm -t native
goo run workloads/byte_lm -t python -- generate "$GOO_BEST_STATE" "the sun"
```

The best state can come from step 4, 8 or 12. This example selected
step 12 with loss 3.986397 on 30 held-out predictions. The generated
text was still noisy at this point.

- Every validation report is eligible, including the final one.
  Ending between multiples of `GOO_EVAL_EVERY` adds one candidate.
  At the default interval of zero, only final reports are compared.
  Compare runs with the same evaluation steps for reproducibility.
- Compare the unrounded mean loss. A tie keeps the earlier state.
  A nonfinite score produces a diagnostic and skips the best save.
  Until a candidate wins, the best file stays untouched.
- A full state saved while tracking a winner includes
  `best_validation` with `step`, `loss`, `tokens` and `dataset`.
  A restart restores that threshold and checks the validation format,
  field, path, size and modification time, including every shard.
  Keep the input files unchanged. File metadata can miss edits.
  Resuming an older state without a record starts a new comparison.
- Give the best file its own path, separate from every input, the
  latest state and weights. Each improvement replaces that file.
  Keep one writer per destination. If you move a run, copy both
  files. Goo reads the threshold from `GOO_RESUME` alone. A change
  of destination creates a new file only on improvement. Disabling
  selection omits the record from subsequent saves.
- With selection enabled, evaluation precedes any save at that step.
  The winning and latest states can each take a full checkpoint's
  worth of disk space, plus a temporary file during replacement.
  Files are replaced independently. Only use trusted checkpoints.

See [the three-seed comparison](selection.md), the [restart checks](../../tests/best_validation.py)
and [RFC 0195](../../rfcs/0195-best-validation-state.md).

## Export a standalone model

Use one file for generation or as a starting point for a new
optimizer. Keep the original [training state](#resume-training) if
you need to continue at the exact next update.

| File | How to write it | How to load it in Python |
| --- | --- | --- |
| Restart state | `GOO_SAVE_STATE=run.pt` | `lm.load_checkpoint("run.pt")` or `lm.load_model("run.pt")` for inference, `GOO_RESUME` to restart |
| Model with architecture and optional tokenizer | `export_model run.pt model.pt` or `lm.save_model(model, "model.pt")` | `lm.load_model("model.pt")` |
| Plain PyTorch state dictionary | `GOO_CHECKPOINT=weights.pt` | `lm.load_weights("weights.pt", options, variant="default")` with the original configuration |

For example, save the weights and full training state from the same
AdamW run. Export from the state on CPU. Use separate paths for the
input and output, including links. A successful export replaces an
existing output. Use a single writer per file.

```sh
mkdir -p target/models
export GOO_DEVICE=cpu GOO_WIDTH=128 GOO_LAYERS=4 GOO_CONTEXT=32 GOO_STEPS=8
GOO_SAVE_STATE=target/models/train.pt GOO_CHECKPOINT=target/models/weights.pt \
  goo run workloads/byte_lm -t python
goo run workloads/byte_lm -t native -- export_model target/models/train.pt target/models/model.pt
wc -c target/models/*.pt
goo run workloads/byte_lm -t python -- generate target/models/model.pt "the sun"
```

On Linux with PyTorch 2.15.0 and CPython 3.14 this produced a
7,265,894-byte training state and a 2,413,453-byte model. The raw
state dictionary took 2,414,989 bytes. The model and full checkpoint
gave identical token IDs in the generation example. File sizes vary
with tensor layout and PyTorch version.

An installed Python client can export a live model directly.

```python
import torch
import byte_lm as lm

model = lm.create_transformer(options={"context": 8, "tie_embeddings": True})
inputs = torch.tensor([[1, 2, 3]])
model.eval()
expected = lm.logits(model, inputs)
lm.save_model(model, "model.pt")
loaded = lm.load_model("model.pt")
torch.testing.assert_close(lm.logits(loaded, inputs), expected)
assert loaded["tokens"].weight is loaded["head"].weight

loaded.train()
optimizer = torch.optim.AdamW(loaded.parameters(), lr=0.001)
loss = lm.train_adamw(loaded, optimizer, inputs, inputs + 1)
assert loss.isfinite()
```

- Only open trusted files. `load_model(path, device="cpu")` maps
  the file on the CPU with PyTorch's restricted loader and returns
  an evaluation model on the requested device. Keep that file intact
  while it is mapped. A kernel model also requires `train_ops`.
- `save_model(model, path, vocab=b"")` accepts Goo's standard and
  kernel architectures with FP32 parameters. It takes a compact CPU
  copy and preserves shared embeddings and attention mode. Plan for that extra memory
  during export. The file omits optimizer state, file paths, random
  generators, training policies, custom hooks and gradients. Changes
  to the architecture made by a Python client cannot be described by
  this format.
- The [saved tokenizer](#save-the-tokenizer-with-the-checkpoint)
  travels with the model. For a new model, pass the fitted vocabulary
  as `vocab=rules`. An explicit vocabulary must match any attached
  one. Keep external tokenizers separately and pass their IDs to
  `generate`. The tokenizer and weights can retain training content.
- The [exporter](src/standalone.goo) uses a temporary file in the
  destination directory and publishes it with mode `0600`. A failed
  write leaves the previous file intact. See [RFC 0201](../../rfcs/0201-standalone-models.md)
  and [the cross-host checks](../../tests/standalone_model.py).

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_standalone_model -- --ignored --nocapture
```

## Generate from a checkpoint

This model and the [rotary decoder](../rotary_lm/README.md#sample-a-continuation)
share [token selection](../../packages/tensors/README.md#sample-token-ids).
Use each model's own checkpoint loader and cache settings.

Train on the four embedded lines and ask the model to finish a line.
Stop at the first new newline byte. The second command uses Linux
native hosting. Use `-t python` for both commands on other systems.

```sh
GOO_CONTEXT=32 GOO_LOSS_LAYOUT=flat GOO_STEPS=256 GOO_SAVE_STATE=run.pt goo run workloads/byte_lm -t python
GOO_STOP_ID=10 goo run workloads/byte_lm -t native -- generate run.pt "the sun"
```

On CPU with PyTorch 2.15.0 and the default seed, both hosts returned
the same JSON. This tiny model memorized a training line. Use
[held-out loss](#evaluate-held-out-text) to measure generalization.

```json
{"text":"the sun sets over the sea.\n","ids":[116,104,101,32,115,117,110,32,115,101,116,115,32,111,118,101,114,32,116,104,101,32,115,101,97,46,10]}
```

The command takes a [standalone model](#export-a-standalone-model)
or full [training state](#resume-training) and a nonempty UTF-8 prompt for a 256-entry byte model or a model with a
[saved tokenizer](#save-the-tokenizer-with-the-checkpoint). It ignores
corpus, vocabulary path and training output settings. `ids` includes
the prompt and exact output IDs. For the byte model each ID is one
byte. `text` uses the replacement character for malformed
UTF-8. With the [bytecode wheel installed](#run-from-a-python-environment),
try a seeded sample from the 16 highest scores at each step.

```sh
GOO_NEW_TOKENS=16 GOO_TEMPERATURE=0.8 GOO_TOP_K=16 python3 -I -m byte_lm generate run.pt "the sun"
```

| Setting | Python argument | Default | Effect |
| --- | --- | --- | --- |
| `GOO_DEVICE` | `device` when loading | `cpu` | Load the model on this device |
| `GOO_NEW_TOKENS` | `max_new_tokens` | `32` | Maximum additional tokens. Zero copies the prompt |
| `GOO_TEMPERATURE` | `temperature` | `0.0` | Zero picks the largest score. A positive finite value enables sampling |
| `GOO_TOP_K` | `top_k` | `0` | Use all scores or restrict sampling to the highest `k` |
| `GOO_SEED` | `seed` | `42` | Private generator for sampling, from 0 through 2⁶³ − 1 |
| `GOO_STOP_ID` | `stop_id` | `-1` | Stop on this newly produced ID. `-1` disables stopping |
| `GOO_KV_CACHE` | `use_cache` | `0` | Set to `1` to reuse keys and values until the context window slides |

### Cache attention during generation

Use the cache when the model has room for more tokens after a long
prompt. Each layer computes the full prompt once, then processes a
single new position at a time. Pass `use_cache=True` to either
`generate` or `generate_bytes`.

```sh
GOO_KV_CACHE=1 GOO_STOP_ID=10 goo run workloads/byte_lm -t python -- generate run.pt "the sun"
```

```python
import torch
import byte_lm as lm

model = lm.load_model("run.pt")
prompt = torch.tensor([list(b"the sun")])
ids = lm.generate(model, prompt, 16, use_cache=True)
data, values = lm.generate_bytes(model, b"the sun", 16, use_cache=True)
assert values == ids[0].tolist()
```

The cache lives for one request and never becomes part of a checkpoint.
It uses [causal attention](#choose-causal-attention) for the initial
prompt and lets each new query see the whole initialized prefix.
The original model's training and attention settings stay in place.
Different operation shapes may round differently. Nearly tied
predictions can change, even for greedy sampling.

**A full window removes the benefit.** This model learns absolute
positions. Once the window slides, every remaining position changes.
Goo recomputes that window from position zero and uses the original
attention path. It skips allocation for prompts that already fill the
window and for requests of at most one new token.

For `P` prompt tokens and a budget of `N` new tokens, each layer
reserves two tensors of `min(context, P + N - 1)` positions per row.
Multiply that length by twice the batch size, layer count, model
width and bytes per element to estimate the extra storage. An early
stop can leave part of each buffer unused.

#### Compare complete requests

The [generation benchmark](../generation_profile/src/main.goo)
checks every generated ID and reports the median and range of five
requests per path. It warms up each path once and alternates the
timing order. Each request includes prompt processing, allocation
and 32 greedy tokens. The model has four layers, four heads, width
64, a byte vocabulary and SDPA enabled. The input is one random row.

```sh
goo run workloads/generation_profile -t python
goo run workloads/generation_profile -t native
```

These medians are new tokens per second on a shared Ryzen 9 5900X
with CPython 3.14, PyTorch 2.15.0 and one FP32 CPU thread. The
storage column counts only keys and values.

| Prompt | Context | Cache KiB | Bytecode full | Bytecode cached | Native full | Native cached |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 8 | 1,056 | 78 | 969.5 | 1,078.6 | 672.1 | 710.9 |
| 128 | 1,056 | 318 | 394.1 | 1,225.9 | 309.0 | 600.8 |
| 512 | 1,056 | 1,086 | 85.8 | 818.8 | 74.1 | 523.7 |
| 1,024 | 1,056 | 2,110 | 31.3 | 448.4 | 28.0 | 378.2 |
| 60 | 64 | 128 | 793.0 | 800.3 | 505.1 | 538.0 |

At 1,024 tokens, full requests ranged from 26.8 to 33.6 tokens/s
across hosts. Cached requests ranged from 316.7 to 515.3. The
ranges overlapped on the eight-token prompt and the sliding window.
[Per-step checks](../../tests/generation_cache.py) compare cached
scores with full-context PyTorch, count live buffers and test cleanup
after interrupted decoding. See [RFC 0215](../../rfcs/0215-generation-cache.md). The same benchmark can also
[compare two unequal rotary prompts](../rotary_lm/README.md#compare-full-and-cached-decoding).

### Save the tokenizer with the checkpoint

Set `GOO_BPE_VOCAB` to the [GBPE vocabulary](../../packages/bpe/README.md)
used to prepare the training and validation IDs. Supply only `u16le`
or `u32le` files, including every entry of a shard manifest. The
trainer uses the actual number of entries. An explicit
`GOO_VOCAB_SIZE` must agree. The trainer can check the rules and ID
bounds. A packed file alone cannot prove which tokenizer produced it.

Use fresh paths in this short example. The training sample is small
and the generated text will be rough. The first two commands use
the portable Wasm tool. The last two require PyTorch.

```sh
mkdir -p target/saved
goo run workloads/prepare_tokens -t wasm -- fit workloads/byte_lm/train.txt 280 target/saved/model.bpe
goo run workloads/prepare_tokens -t wasm -- encode target/saved/model.bpe workloads/byte_lm/train.txt target/saved/train.bin
GOO_BPE_VOCAB=target/saved/model.bpe GOO_CORPUS_FORMAT=u16le GOO_CORPUS=target/saved/train.bin \
  GOO_CONTEXT=4 GOO_STEPS=8 GOO_SAVE_STATE=target/saved/run.pt goo run workloads/byte_lm -t python
goo run workloads/byte_lm -t python -- generate target/saved/run.pt "the sun"
```

The 86 input bytes produced 56 tokens with 267 entries, below the
requested limit of 280. The prompt `the sun` begins with the IDs
`[262, 115, 117, 110]` because the first token covers `the `.
The CLI returns the actual token sequence, including the prompt.
Stop IDs can refer to learned tokens.

A full checkpoint stores the exact rules in `settings["bpe_vocab"]`.
Treat them like training data. They can contain pieces of the
original text. For a restart, keep the corpus files unchanged and
provide the same vocabulary bytes. The vocabulary file can move.
Substituting a different vocabulary of the same size fails. Use
distinct paths for data, vocabulary, weights and training state.

To generate on another machine, the trusted checkpoint and the
[installed trainer](#run-from-a-python-environment) are sufficient
for the default model. The kernel model also needs `train_ops`.
No separate `goo_bpe` module or original data files are needed.

```python
import byte_lm

model = byte_lm.load_checkpoint("target/saved/run.pt")
assert byte_lm.bpe_vocabulary(model).startswith(b"GBPE\x01")
prompt = b"the sun"
raw, ids = byte_lm.generate_bytes(model, prompt, max_new_tokens=4)
assert raw.startswith(prompt) and ids
print(raw.decode("utf-8", errors="replace"))
```

`generate_bytes` accepts arbitrary nonempty bytes and the same
sampling arguments as `generate`. It returns complete bytes and
IDs. Keep both when the output contains incomplete UTF-8 or a
sequence that would merge differently if encoded again. The BPE
prompt and decoded result each have a 2 MiB limit. The prompt
token count plus generation budget cannot exceed 2,097,152.
The CLI also has the [JSON size limit](../../docs/standard_library.md#json).

`bpe_vocabulary(model)` returns `b""` for an unannotated or
weights-only model. `generate_bytes` treats such a 256-entry model
as a raw byte model. For other tokenizers use [integer prompts](#use-a-tokenizer-from-python).
[Checkpoint tests](../../tests/saved_vocabulary.py) compare
cross-host restarts, corrupted settings, process-independent
sampling and generation after removing the source files.

### Use a tokenizer from Python

When your project uses [packed IDs](#train-on-packed-token-ids), use
its original tokenizer to supply a batch and decode the results.
Here the tokenizer is UTF-8, so each token is one byte.

```python
import byte_lm
import torch

model = byte_lm.load_checkpoint("run.pt")
prompt = torch.tensor([list(b"the sun")], dtype=torch.long)
ids = byte_lm.generate(model, prompt, max_new_tokens=12)
assert ids.shape == (1, 19)
assert torch.equal(ids[:, :7], prompt)
print(bytes(ids[0].tolist()).decode("utf-8", errors="replace"))
```

Use a dense `torch.long` tensor of shape `[batch, length]` on the
model device. Both dimensions must be positive. Every ID must be in
the model vocabulary. For each new token the [sampler](src/generation.goo)
looks at the most recent context window, numbers its positions from
zero and computes vocabulary scores for the last position. It
recomputes attention each time. A finished row repeats the stop ID
until the last row finishes or the budget runs out. The sampler
restores the model's training flags and random streams, and leaves
existing gradients alone. Repeat sampling on the same device and
software. Ties at the top-`k` boundary can affect which IDs qualify.

Only open trusted files. The [loader](src/inference.goo) uses
`weights_only=True`, maps storages on CPU and assigns the saved FP32
parameters into an empty model. It returns the model in evaluation
mode. A kernel model needs the installed `train_ops` extension. For
a plain `GOO_CHECKPOINT` file use
`byte_lm.load_weights("weights.pt", options, variant="default")`.
Pass the original [dimensions](#choose-transformer-dimensions),
including the head count, and the right variant. Weight shapes alone
cannot recover them. A full state records both.

See [RFC 0186](../../rfcs/0186-token-generation.md) and the
[independent generation checks](../../tests/generation.py).

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_generation -- --ignored --nocapture
```

## Evaluate held-out text

Save some examples for validation. Keep them out of the training
corpus, including duplicate copies. This example trains on the embedded
text and checks [two separate lines](validation.txt) at steps 3 and 5.

```sh
GOO_EVAL_CORPUS=workloads/byte_lm/validation.txt GOO_EVAL_EVERY=3 GOO_STEPS=5 goo run workloads/byte_lm -t python
GOO_EVAL_CORPUS=workloads/byte_lm/validation.txt GOO_EVAL_EVERY=3 GOO_STEPS=5 goo run workloads/byte_lm -t native
```

Both CPU hosts printed this report.

```text
step 3  validation loss 5.513847  perplexity 248.103798  65 tokens
cpu  fixed batch loss 5.8075 -> 5.0637
step 5  validation loss 5.313811  perplexity 203.122842  65 tokens
```

Each evaluation reads the file once, with the same normalization as
training. The two formats are independent. For example, use
`GOO_EVAL_FORMAT=jsonl GOO_EVAL_TEXT_FIELD=body` to validate on
JSON Lines while training on text. The file must yield at least
`GOO_CONTEXT + 1` UTF-8 bytes. The trainer checks for shared files across training,
validation, restart and weights paths. Check for duplicate examples
in different files when preparing your dataset.

The sample uses the default context and has 66 bytes. The first byte gives context. Each remaining
byte contributes one prediction, using up to 16 preceding bytes.
Although windows overlap, the first window scores all 16 positions
and later windows score only the final position. Loss is the sum of
negative log probabilities divided by the number of predictions.
Perplexity is the exponential of this loss. These are byte-level
scores. Compare runs on the same held-out text and tokenization.

Periodic evaluation follows the global step after a restart. It runs
outside CUDA graph capture and counts toward training time. Final
evaluation runs once outside the timer, even on an interval boundary.
Validation uses its own reader, disables gradient recording and
autocast and restores each module's training mode. It leaves training
batches, gradients and random state in place.

From Python, import a compiled `byte_lm` module and call
[`evaluate`](src/evaluation.goo) directly. The function takes a model,
file path, format, JSON field and chunk size. Use a separate output
directory for bytecode so Python cannot pick up an old extension with
the same name. From the repository root, start a matching interpreter.

```sh
goo build workloads/byte_lm -t python --out-dir target/byte_lm_python
PYTHONPATH=target/byte_lm_python python3 -P
```

```python
import byte_lm

model = byte_lm.create_model()
report = byte_lm.evaluate(model, "workloads/byte_lm/validation.txt")
print(report["tokens"], report["batches"])
```

This prints `65 4`. Use `report["loss"]` and `report["perplexity"]`
for the numeric scores. `evaluate` takes up to 16 rows at a time.
To change this limit, use `evaluate_batched(model, path, batch_size=8)`.
Both functions take the model's context length and default to
`format="text"`, `field="text"` and `chunk_size=4096`.
The [verification suite](../../tests/evaluation.py)
compares them with independent next-byte predictions, checks cleanup
after errors and compares the complete training state after a restart.
See [RFC 0172](../../rfcs/0172-held-out-evaluation.md) for details.

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_evaluation -- --ignored --nocapture
```

## Stream a text file

By default the whole corpus must fit in memory and its tokens must fit on
the training device. The sequential sampler reads bounded chunks and sends
one batch at a time to the device. Choose a seekable UTF-8 file and keep
`GOO_CUDA_GRAPH=0`. Graph replay would skip the host reads.

```sh
GOO_CORPUS=README.md GOO_SAMPLER=stream GOO_TIMING=1 goo run workloads/byte_lm -t python
GOO_CORPUS=README.md GOO_SAMPLER=stream GOO_TIMING=1 ./byte_lm
```

All samplers convert CRLF and CR to LF before encoding the text as UTF-8.
To estimate the work for one pass over UTF-8 shards, run
`goo run examples/corpus_stats.goo -- train.txt eval.txt` from the
repository root. The [tool](../../examples/corpus_stats.goo) counts
normalized bytes, lines and 16-token context windows independently for
each file. It uses bounded binary reads and assumes valid UTF-8.

For a file of 51 bytes after conversion, a pass gives 35 rows, in batches
of 16, 16 and 3. The first row predicts bytes 1 through 16 from bytes 0
through 15. The last row predicts the last byte. The first batch also
serves as the fixed probe. A fourth update starts a new pass at byte zero.
Changing the read size leaves all these batches unchanged. The
[reader](src/stream.goo) keeps at most 31 unbatched bytes between reads
alongside packed groups for a bounded chunk. A partial batch counts as
one update and contributes its actual number of tokens to throughput.

To check the inputs, labels, cleanup and weights against a whole-file
[reference](../../tests/streaming.py), or measure throughput and peak
resident memory for both CPU hosts on Linux, run

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_streaming -- --ignored --nocapture
cargo build --release --locked
bun run scripts/benchmark_streaming.ts
```

The benchmark uses one PyTorch thread, 1,024 characters per read and a
fresh process per sample. One local run on a Ryzen 9 5900X with PyTorch
2.15.0 and CPython 3.14 gave these results. Peak RSS includes PyTorch,
model initialization and the optimizer. Training time starts after the
first read and initial probe and includes the remaining reads.

| Input and work | CPython tokens/s | Peak MiB | Native tokens/s | Peak MiB |
| --- | ---: | ---: | ---: | ---: |
| 4,112 bytes, full pass | 65,729 | 686.4 | 66,916 | 687.7 |
| 65,551 bytes, full pass | 72,359 | 686.8 | 76,974 | 686.3 |
| 128 MiB sparse file, first 256 updates | 70,859 | 687.1 | 71,494 | 688.0 |

## Train from JSON Lines

Try the [three-document shard](train.jsonl) from the repository root.
Inspect the records first, then run the same three updates on either host.

```sh
goo run examples/jsonl_stats.goo -- workloads/byte_lm/train.jsonl
GOO_CORPUS=workloads/byte_lm/train.jsonl GOO_CORPUS_FORMAT=jsonl GOO_SAMPLER=stream GOO_STEPS=3 goo run workloads/byte_lm -t python
GOO_CORPUS=workloads/byte_lm/train.jsonl GOO_CORPUS_FORMAT=jsonl GOO_SAMPLER=stream GOO_STEPS=3 goo run workloads/byte_lm -t native
```

The inspector reports `valid=3 rejected=0 text_bytes=38`. The trainer
uses only the `text` string from each object. For another key, such as
`body`, set `GOO_TEXT_FIELD=body` when training. The inspector checks
the default key. The [reader](src/documents.goo) converts CRLF and CR
inside each string to LF and adds one LF per document, including empty
strings and strings that already end with a newline.

This gives the model 41 bytes and 25 overlapping windows per pass.
Windows can span documents within a pass. The three updates use 16, 9
and 16 windows. The last update starts a new pass.

The random sampler loads every document into memory. Streaming uses
[bounded file reads](../../docs/standard_library.md#streaming-lines)
and packs one document at a time. A line may contain up to 16 MiB
including metadata. `GOO_CHUNK_CHARS` limits how many encoded bytes
enter the window builder at once. It leaves the line limit unchanged.
On a malformed record the trainer reports the path, one-based line
number and reason, then stops without replacing the checkpoint.
Streaming validates only the records it consumes.

The [streaming benchmark](../../scripts/benchmark_streaming.ts) also
holds 6,144 training bytes constant while padding the metadata in 128
records. Both CPU hosts matched the plain text loss reports for all 383
updates. In one local run with CPython 3.14 and PyTorch 2.15.0, peak
resident memory went from 687.0 to 687.3 MiB on CPython and stayed at
687.7 MiB on native as the file grew from 9,344 to 16,786,560 bytes.
These measurements include PyTorch and depend on the record size.

## Train on packed token IDs

Keep your existing tokenizer and pass its numeric IDs to Goo.
This example uses a vocabulary of 512 entries. ID 511 occupies one
position in the model.

```python
from pathlib import Path
import struct

ids = [1, 257, 7, 511, 42, 256, 3, 300] * 8
Path("tokens.bin").write_bytes(struct.pack("<64H", *ids))
```

You can also [write the same file in Goo](../../packages/datasets/README.md#write-packed-tokens)
on Wasm, CPython or native Linux. Either producer replaces `tokens.bin`.

```sh
goo run workloads/token_ids -t wasm -- tokens.bin
GOO_CORPUS=tokens.bin GOO_CORPUS_FORMAT=u16le GOO_VOCAB_SIZE=512 GOO_SAMPLER=stream GOO_STEPS=3 goo run workloads/byte_lm -t python
```

Here 128 bytes encode 64 tokens. One pass yields 48 windows of 17
tokens, or three full batches. On CPU the fixed probe loss fell from
6.3022 to 5.5781. Substitute `-t native` to train with the compiled
executable on Linux.

| Format | Bytes per ID | Python `struct` code | Largest representable ID |
| --- | ---: | --- | ---: |
| `u16le` | 2 | `<H` | 65,535 |
| `u32le` | 4 | `<I` | 4,294,967,295 |

- Write unsigned little-endian integers consecutively, without a header,
  delimiters or padding. Include special tokens yourself. Keep the
  tokenizer version and vocabulary mapping with the dataset and weights.
- Choose `GOO_VOCAB_SIZE` to cover every ID, from 0 through
  `GOO_VOCAB_SIZE - 1`. The workload accepts up to 262,144 entries.
  With a size of 511 the example fails on ID 511. The embedding,
  output projection and logits all grow with vocabulary size. At
  65,536 entries, the default full batch has 64 MiB of FP32 logits alone.
- Each file needs at least `GOO_CONTEXT + 1` complete IDs. [The reader](src/tokens.goo)
  checks the length up front. It converts unsigned words to `torch.int64`
  and checks the maximum on CPU before indexing on the selected device.
  `random` loads the entire file. With `stream` or `shuffle` a read takes
  up to `GOO_CHUNK_CHARS` whole IDs. The trainer checks each block when
  it needs it, so a later invalid ID can fail after earlier updates.
- Use `GOO_EVAL_FORMAT=u16le` or `u32le` for a separate validation file.
  `N` tokens give `N - 1` held-out predictions. Compare perplexity only
  with the same tokenizer, examples and context rules.
- A [manifest](#train-on-shards) can mix files of different widths
  using the same vocabulary. A [restart](#resume-training) checks
  every encoding and the vocabulary size. Existing 256-token restart
  files keep working.

From Python, [import the compiled module](#evaluate-held-out-text) to
create a model and inspect a block without running the trainer.

```python
from pathlib import Path
import byte_lm

model = byte_lm.create_token_model("cpu", 512)
rows = byte_lm.packed_sequences(Path("tokens.bin").read_bytes(), "u16le", 512, "cpu")
assert tuple(rows.shape) == (48, 17)
assert rows[0, 3].item() == 511
report = byte_lm.evaluate(model, "tokens.bin", "u16le", "", 4096)
assert report["tokens"] == 63
```

The returned rows share overlapping views of a new long tensor.
The original bytes can be released. Use
`create_token_kernel_model(device, train_ops, vocab_size)` with the
[Goo kernels](#train-with-differentiable-goo-kernels). The existing
`create_model` and `create_kernel_model` functions use 256 entries.

See [RFC 0174](../../rfcs/0174-packed-token-ids.md) and the
[PyTorch comparison](../../tests/token_ids.py). It checks the logits,
gradients, labels, optimizer updates and held-out loss on both hosts,
including mixed-width restarts and an update with ID 65,539.

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_token_ids -- --ignored --nocapture
```

## Train on shards

Use a [JSON manifest](train_shards.json) to train on an ordered group
of files. Each relative path starts in the manifest's directory.
You can mix text, JSON Lines and [packed ID files](#train-on-packed-token-ids).
Each JSON Lines entry selects its own field, which defaults to `text`.

```json
[
  { "path": "train.txt" },
  { "path": "train.jsonl", "format": "jsonl", "field": "text" }
]
```

First [inspect the order](../../packages/datasets/README.md) without
PyTorch. Then train with either `stream` or `shuffle`.

```sh
goo run workloads/shard_plan -t wasm -- workloads/byte_lm/train_shards.json
GOO_CORPUS=workloads/byte_lm/train_shards.json GOO_CORPUS_FORMAT=shards GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=2 GOO_STEPS=6 goo run workloads/byte_lm -t python
```

The sample reads [train.txt](train.txt) and then
[train.jsonl](train.jsonl). A short final batch trains at its actual
size before switching files. Every shard must contain at least
`GOO_CONTEXT + 1` tokens after decoding. The first example in a new file starts with its
first token. Windows and shuffle groups never cross file boundaries.
Inside a JSON Lines shard, documents are still joined with newlines.
The shuffle generator continues across files and passes.

Each stream keeps one active reader. Memory includes the manifest,
file metadata, active read buffers and one group. The entire dataset
can be larger than memory. The manifest must fit in the standard
library's JSON limits. Keep it and the files immutable. Only use
trusted manifests, since paths can refer to other directories.

For [restarts](#resume-training) the checkpoint records the current
file and its reader position. Goo checks the ordered list of file
paths, formats, fields, sizes and modification times. A change in
another shard can invalidate a restart even if that shard has already
been read. A repeated entry intentionally repeats that shard.

Use `GOO_EVAL_FORMAT=shards` and `GOO_EVAL_CORPUS` for a separate
validation manifest. The trainer rejects files shared between splits,
including hard links. Evaluation starts a fresh prediction context for
each file, adds all token losses and divides by the combined prediction
count. A file of `N` tokens contributes `N - 1` predictions. Python
callers can pass `"shards"` to `byte_lm.evaluate` as well.

See [RFC 0173](../../rfcs/0173-ordered-shards.md) for the rules and the
[independent comparison](../../tests/shards.py) for exact inputs,
labels, file transitions, restarts and reader cleanup.

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_shards -- --ignored --nocapture
```

The [streaming benchmark](../../scripts/benchmark_streaming.ts) also
checks that extending a second shard leaves the first 256 updates
unchanged. These CPU measurements used CPython 3.14 and a fresh
process for each run. The file sizes exclude the manifest.

| Sampler and host | Peak RSS with 4,128 bytes | Peak RSS after adding 128 MiB |
| --- | ---: | ---: |
| Sequential, bytecode | 685.2 MiB | 685.1 MiB |
| Sequential, native | 686.7 MiB | 686.9 MiB |
| Shuffled, bytecode | 687.4 MiB | 684.2 MiB |
| Shuffled, native | 686.3 MiB | 686.2 MiB |

The figures include PyTorch, model and optimizer memory. The extra
data lies after the measured training prefix. This checks that the
reader can stop early. It does not measure a full pass over 128 MiB.

## Shuffle windows while streaming

Use `GOO_SAMPLER=shuffle` to mix nearby examples in any supported file format.
The trainer reads up to `GOO_BATCH_SIZE * GOO_SHUFFLE_BATCHES` windows at a time,
then trains on them in a reproducible order. Keep `GOO_CUDA_GRAPH=0`.

```sh
GOO_CORPUS=workloads/byte_lm/train.jsonl GOO_CORPUS_FORMAT=jsonl GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=2 GOO_SEED=42 GOO_STEPS=3 goo run workloads/byte_lm -t python
GOO_CORPUS=workloads/byte_lm/train.jsonl GOO_CORPUS_FORMAT=jsonl GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=2 GOO_SEED=42 GOO_STEPS=3 goo run workloads/byte_lm -t native
```

For the 25 windows in this example, the first four rows start at byte
offsets 4, 21, 24 and 18. All 25 participate exactly once in the first
two updates. The third starts a fresh pass with offsets 11, 21, 14 and
22. Each row keeps its original 16 inputs and the corresponding labels.
On both local CPU hosts the fixed probe loss fell from 5.7543 to 5.2585.

This is a local shuffle. Windows stay inside their group. A larger
group mixes more windows across batches and requires more memory and
read-ahead. An invalid document needed to fill the current group fails
the run before its first update. A group size of one batch changes only
the order within each batch.

Use unsigned decimal digits for the seed and group size. `GOO_SEED`
sets the initial PyTorch state for all samplers. A separate
[Goo generator](../../docs/standard_library.md#seeded-sampling) uses
the same seed for the shuffle and continues across passes. The order
is independent of `GOO_CHUNK_CHARS` and model operations. Numerical
results can still differ between devices and library versions.

The [benchmark](../../scripts/benchmark_streaming.ts) runs each sampler
in a fresh process for each file and host. In one local CPU run with
seed 42 and groups of 16 batches, a full pass over 65,551 text bytes
took 4,096 updates. The same run measured the first 256 updates of a
128 MiB sparse file. In both modes they matched the training reports
for the complete 4,112-byte prefix.

| Sampler and host | Full pass tokens/s | Full pass peak MiB | 128 MiB prefix peak MiB |
| --- | ---: | ---: | ---: |
| Sequential CPython | 75,776 | 688.1 | 688.6 |
| Sequential native | 70,178 | 689.2 | 689.1 |
| Shuffled CPython | 58,169 | 687.0 | 686.7 |
| Shuffled native | 59,824 | 688.6 | 688.3 |

These process peaks include PyTorch. The shuffle spends extra time
generating and sorting keys and selecting rows.

## Keep token scores contiguous

For a large vocabulary, try `GOO_LOSS_LAYOUT=flat`. Both layouts
compute mean next-token cross entropy. With `sequence` the model
presents scores as `[batch, vocabulary, time]`. With `flat` every
token has one row of consecutive scores. The [loss](src/model.goo)
checks that the label shape matches the input before flattening
both batch and time. A shifted label tensor may need a small copy.

```sh
goo run workloads/token_ids -t wasm -- tokens.bin
GOO_CORPUS=tokens.bin GOO_CORPUS_FORMAT=u16le GOO_VOCAB_SIZE=512 GOO_SAMPLER=stream GOO_LOSS_LAYOUT=flat GOO_STEPS=3 goo run workloads/byte_lm -t python
```

In Python, call `byte_lm.set_loss_layout(model, "flat")` before
training. This selects the layout for that model's probe and updates.
Both variants return the original `[batch, time, vocabulary]` logits.
Validation still scores each held-out prediction separately.

Different reduction orders can produce slightly different gradients
and eventually different weights. A [restart](#resume-training) requires
the same layout. Older training states use `sequence`. The setting
does not appear in weights-only exports.

### Profile a complete update

[The profiler](../step_profile/src/main.goo) generates fresh random
ID batches with a fixed seed, runs the default model, computes the
loss, backpropagates and takes an AdamW step. Give it three warmup
steps, then profile three complete updates with each layout.

```sh
GOO_PROFILE=1 GOO_STEPS=3 GOO_LOSS_LAYOUT=sequence goo run workloads/step_profile -t native
GOO_PROFILE=1 GOO_STEPS=3 GOO_LOSS_LAYOUT=flat goo run workloads/step_profile -t native
```

Each table groups operations by input shape. With 32,768 classes on
CPU, copies of `[16, 32768, 16]` and `[16, 16, 32768]` accounted for
about 22% of self CPU time on both hosts with `sequence`. Neither
appeared among the 20 most expensive operations with `flat`. A
separate two-dimensional copy in the output projection remained.
On this CPU-only host the CUDA-enabled PyTorch profiler also printed
`gpuGetDeviceCount failed with code 100` during startup. It still
produced the CPU table. The unprofiled timing runs use no profiler.

### Measure throughput and peak memory

Run [the comparison](../../scripts/benchmark_loss.ts) outside the
profiler. It uses a fresh process per sample, reverses the run order
on alternate rounds, and times only the updates after warmup. CPU
figures below used an AMD Ryzen 9 5900X with one PyTorch thread,
CPython 3.14, PyTorch 2.15.0 and FP32. Each step processes 16 rows
of 16 tokens. The models have 25,760 and 2,139,040 parameters.

```sh
cargo build --locked --release
GOO_DEVICE=cpu GOO_ROUNDS=5 GOO_VOCAB_SIZE=32768 GOO_STEPS=12 bun scripts/benchmark_loss.ts
GOO_DEVICE=cpu GOO_ROUNDS=5 GOO_VOCAB_SIZE=256 GOO_STEPS=256 bun scripts/benchmark_loss.ts
```

The table gives median throughput, the full range of throughput across
five processes and the highest resident memory including PyTorch.

| Vocabulary | Host | Layout | Median tokens/s | Range | Peak RSS |
| ---: | --- | --- | ---: | ---: | ---: |
| 32,768 | Bytecode | sequence | 825 | 549–878 | 750.5 MiB |
| 32,768 | Bytecode | flat | 1,278 | 1,227–1,391 | 750.8 MiB |
| 32,768 | Native | sequence | 881 | 848–922 | 784.3 MiB |
| 32,768 | Native | flat | 1,283 | 1,277–1,386 | 784.8 MiB |
| 256 | Bytecode | sequence | 62,918 | 55,644–80,689 | 688.6 MiB |
| 256 | Bytecode | flat | 66,842 | 56,167–82,113 | 689.0 MiB |
| 256 | Native | sequence | 56,285 | 54,203–80,066 | 688.7 MiB |
| 256 | Native | flat | 71,907 | 62,389–80,684 | 689.2 MiB |

The larger model improved across all paired samples. For the smaller
one the ranges overlap. The machine shared CPU time with other work.
These measurements cover synthetic inputs and exclude file reads,
validation, model initialization and compilation.

Use `GOO_PRECISION=bf16` to test mixed precision. On a CUDA machine
set `GOO_DEVICE=cuda` for the same timing commands. The benchmark
synchronizes before and after timing and also reports peak allocated
CUDA tensor memory. GPU execution was unavailable for these measurements.

[The reference test](../../tests/loss_layout.py) checks storage
sharing, shape errors, gradients and complete optimizer updates for
both variants in FP32 and BF16. See [RFC 0175](../../rfcs/0175-token-loss-layout.md).

```sh
GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_loss_layout -- --ignored --nocapture
```

## Train with differentiable Goo kernels

The `kernel` model uses [two Goo functions](../train_ops/src/activations.goo)
inside the training graph. The [transformer layer](https://docs.pytorch.org/docs/stable/generated/torch.nn.TransformerEncoderLayer.html)
calls `squared_relu` after the first feed-forward projection. The final
[RMS normalization](https://docs.pytorch.org/docs/main/generated/torch.nn.RMSNorm.html)
uses `sum_squares` to reduce each token's hidden components. Goo
computes the inverse root mean square with PyTorch operations and applies
the trainable weight. Both Goo functions have compiler-generated first-order
derivatives. PyTorch still handles attention, matrix products and the
surrounding gradient graph.

```sh
goo build workloads/train_ops -t extension
export PYTHONPATH="$PWD/workloads/train_ops/build"
GOO_MODEL=kernel goo run workloads/byte_lm -t python
GOO_MODEL=kernel goo run workloads/byte_lm -t native
```

To run on a compatible NVIDIA GPU, rebuild the extension with `--cuda`.
The model and optimizer options are independent.

```sh
goo build workloads/train_ops -t extension --cuda
export PYTHONPATH="$PWD/workloads/train_ops/build"
GOO_DEVICE=cuda GOO_MODEL=kernel goo run workloads/byte_lm -t native
GOO_DEVICE=cuda GOO_MODEL=kernel GOO_OPTIMIZER=clipped_sgd goo run workloads/byte_lm -t native
```

With the embedded corpus and 64 AdamW steps, a local run reduced fixed-batch
loss from 5.8012 to 1.0227 on CPU and from 5.8315 to 0.9756 on CUDA.
The default random sampler draws different batches on CPU and CUDA. On each device the
native executable and CPython bytecode produced identical values for all
17 checkpoint tensors.

## Train in mixed precision

Set `GOO_PRECISION=bf16` on a host with PyTorch bfloat16 support.
This works with either model, either optimizer and optional CUDA
replay. Start with the default model on CPU or reuse the GPU extension
from the preceding section.

```sh
OMP_NUM_THREADS=1 GOO_PRECISION=bf16 goo run workloads/byte_lm -t python
GOO_DEVICE=cuda GOO_MODEL=kernel GOO_PRECISION=bf16 GOO_CUDA_GRAPH=1 goo run workloads/byte_lm -t native
```

The [forward pass and loss](src/model.goo) use a Goo
[context block](../../docs/python.md#use-a-python-context-manager)
around [PyTorch autocast](https://docs.pytorch.org/docs/2.15/amp.html).
Backward and the optimizer run after the block exits. Parameters,
their gradients, checkpoints and fixed-batch probes stay in FP32.
In a local CUDA trace the two squared ReLU kernels used bfloat16
storage. Both kernels for the sum of squares used FP32 storage.

With 64 AdamW updates the `kernel` model reached 1.0220 fixed-batch
loss on CPU and 0.9755 on CUDA. Native and bytecode runs produced
identical FP32 weights on each device. On the test CPU, setting
`OMP_NUM_THREADS=1` before startup avoided substantial overhead even
with `torch::set_num_threads(1)` in the program. Choose the precision
by measuring the workload on your hardware.

The compiled module keeps `train_step` and `train_clipped` as FP32
entry points. Call `train_adamw(model, optimizer, inputs, targets, True)`
or `train_clipped_fused(model, kernels, inputs, targets, rate, True)`
from Python for a mixed-precision step.

## Use a Goo optimizer kernel

The optional [clipped SGD step](src/updates.goo) runs one
[Goo kernel](../train_ops/src/updates.goo) per parameter after PyTorch
finishes backpropagation. It clamps each gradient component to the
interval from −1 to 1 and uses a fixed learning rate of 0.1. The
default model with AdamW works without the extension.

```sh
goo build workloads/train_ops -t extension
export PYTHONPATH="$PWD/workloads/train_ops/build"
GOO_OPTIMIZER=clipped_sgd goo run workloads/byte_lm -t native
```

For CUDA, build the extension with `--cuda` and set `GOO_DEVICE=cuda`
when running. The [kernel guide](../../docs/kernels.md) covers hardware
requirements, precision, profiling and an independent update comparison.

Rebuild `train_ops` along with the trainer. The trainer calls
`train_clipped_fused(model, kernels, inputs, targets, rate, bf16)`.
It passes [a detached weight as the output](../../docs/kernels.md#reuse-a-pytorch-tensor)
of `clipped_step`. The optimizer preserves each parameter's identity
and advances its version once. The checkpoint format stays the same.
Python clients with a positional implementation of `clipped_step` can
keep using `train_clipped` or `train_clipped_sgd`. These functions
still copy a fresh result into each weight.

### Compare clipped SGD updates

Build the compiler in release mode. The [benchmark driver](../../scripts/benchmark_updates.ts)
builds a fresh `train_ops` extension and `byte_lm` bytecode module.
Set `GOO_PYTHON` to an interpreter with PyTorch and matching headers.

```sh
cargo build --locked --release
export GOO_DEVICE=cpu GOO_PRECISION=fp32 GOO_ROUNDS=5
GOO_STEPS=2048 bun scripts/benchmark_updates.ts weights 1024
GOO_STEPS=32 bun scripts/benchmark_updates.ts weights 4194304
GOO_STEPS=128 bun scripts/benchmark_updates.ts step 256
GOO_STEPS=8 bun scripts/benchmark_updates.ts step 32768
GOO_PROFILE=1 cargo test --locked --test kernels tensor_kernels -- --ignored --nocapture
```

Each [fresh process](../../tests/update_comparison.py) times one method
after three warmups. The order rotates between rounds. The `weights`
case updates one FP32 tensor. The `step` case trains the default
transformer on a fixed 16 by 16 batch using the flat loss and the
specified vocabulary. All methods use the same seed and a learning
rate of 0.125 so the multiplication is exact for ordinary FP32 gradients.
On CPU every final parameter and the last loss must match the PyTorch
copy implementation exactly. The measurements include dispatch and
exclude compilation, setup and verification.

On a Ryzen 9 5900X with one host thread, CPython 3.14.10, PyTorch
2.15.0 and Clang 23.1.5, five rounds gave these median times per update
in milliseconds. Parentheses show the minimum and maximum.

| Method | 1,024 weights | 4,194,304 weights | Step, 256 entries | Step, 32,768 entries |
| --- | ---: | ---: | ---: | ---: |
| PyTorch expression and copy | 0.0113 (0.0098–0.0133) | 43.02 (39.87–51.15) | 3.14 (2.92–3.38) | 197.76 (186.18–224.29) |
| Goo kernel and copy | 0.0238 (0.0217–0.0298) | 7.43 (6.39–8.31) | 3.56 (3.11–3.89) | 185.78 (172.87–200.12) |
| PyTorch `add_` after clipping | 0.0048 (0.0040–0.0059) | 6.06 (4.73–6.77) | 2.89 (2.29–2.96) | 183.12 (181.81–186.83) |
| Goo kernel with `out` | 0.0163 (0.0154–0.0186) | 3.28 (2.92–3.74) | 3.37 (3.06–3.54) | 179.19 (167.55–186.77) |

PyTorch `add_` was fastest for the small tensor and byte model.
Reusing a large weight improved both kernel time and maximum process
RSS across rounds. The Goo copy path peaked at 557.7 MiB, compared
with 541.9 MiB for `out`. For a full step with 32,768 entries, all
four ranges overlapped and peak RSS stayed between 645.0 and 645.6 MiB.
These results give no clear whole-step speed or memory advantage at
that size. The [CPU profiler](../../tests/kernels.py) counted 18 fewer
`aten::new_empty` allocations and 18 fewer `aten::copy_` calls per
step with `out`. The removed allocations totaled 103,040 bytes for
256 entries and 8,556,160 bytes for 32,768 entries. Those are cumulative
bytes during an update. Peak RSS includes startup and other model work.

For CUDA set `GOO_DEVICE=cuda`. The driver synchronizes before and
after timing, reports peak allocated CUDA tensor memory and compares
with PyTorch tolerances. Use `GOO_PRECISION=bf16` with `step` to
measure mixed precision. GPU execution was unavailable for this run.

## Replay training on CUDA

Use [CUDA graphs](https://docs.pytorch.org/docs/stable/notes/cuda.html#cuda-graphs)
to reduce the cost of submitting many small operations. This works with
both models and both optimizers, on the native and CPython targets.
The default model with AdamW can skip the extension build and `PYTHONPATH`.

```sh
goo build workloads/train_ops -t extension --cuda
export PYTHONPATH="$PWD/workloads/train_ops/build"
GOO_DEVICE=cuda GOO_MODEL=kernel GOO_CUDA_GRAPH=1 GOO_TIMING=1 GOO_STEPS=512 goo run workloads/byte_lm -t native
```

The [loop](src/steps.goo) runs three real updates on a side stream
to initialize the optimizer and kernels. The [Goo context manager](../../docs/language.md#context-managers)
in `with side = warmup, cuda::stream(side)` makes the side stream
wait for its inputs. The second manager selects that stream for
PyTorch. When PyTorch restores the original stream, `exit` on `Warmup`
makes it wait for the work queued on the side stream. Both steps run
even if an update raises.

After warmup, the loop captures one fixed-shape step and replays it
for each remaining update. For runs of three steps or fewer, every
update runs directly. [AdamW](https://docs.pytorch.org/docs/stable/generated/torch.optim.AdamW.html)
uses `capturable=True` when replay is enabled.

Host code that records mutations runs during capture. Replaying the
device work skips that host code, so keep external autograd graphs
that depend on an older parameter value out of the replay loop.

Sampling runs **inside** the graph so each replay draws a new batch.
The selected batch shape stays constant, by default 16 rows of 16 input tokens.
Loss reporting runs outside the graph every 16 steps. Changes to the
workload that vary the shape or read device values on the host during
an update require revisiting capture. Keep `GOO_CUDA_GRAPH=0` for CPU.

Timing includes sampling, optimizer initialization on the first step,
warmup, capture, reporting and a final device synchronization. It
excludes process startup, data loading, model construction, fixed-batch
probes and checkpoint writing. Throughput counts 256 tokens per update.

Run [the benchmark](../../scripts/benchmark_training.ts) after
`cargo build --release --locked`. It compiles the native program and
CUDA extension once in a temporary directory, then launches five fresh
processes per mode and step count, alternating which mode runs first.

```sh
OMP_NUM_THREADS=1 bun run scripts/benchmark_training.ts
OMP_NUM_THREADS=1 GOO_PRECISION=bf16 bun run scripts/benchmark_training.ts
```

Local medians on an NVIDIA RTX 3080 Ti with the embedded corpus, the
`kernel` model and AdamW compare two modes of the same Goo program.
The starting fixed-batch loss was 5.8315. Timings vary with host load.
BF16 was slower for this small model in these runs.

| Precision | Updates | Direct time (tokens/s) | Replay time (tokens/s) | Final loss, direct / replay |
| --- | ---: | ---: | ---: | ---: |
| FP32 | 64 | 0.516 s (31,727) | 0.235 s (69,676) | 0.9756 / 0.9756 |
| FP32 | 512 | 2.597 s (50,472) | 0.450 s (291,438) | 0.1656 / 0.1656 |
| BF16 | 64 | 0.855 s (19,159) | 0.483 s (33,894) | 0.9756 / 0.9755 |
| BF16 | 512 | 3.510 s (37,348) | 0.671 s (195,426) | 0.1656 / 0.1653 |

Changing `GOO_CUDA_GRAPH` also changes AdamW's `capturable` setting.
The two settings can produce different updates. In a separate 64-step
BF16 control, switching only `capturable` from false to true in direct
execution reproduced the change in loss. The maximum absolute parameter
difference from the replay checkpoint went from 0.0992 to zero.

The [CUDA integration test](../../tests/replay.py) compares both hosts
to direct execution with identical optimizer settings. It checks
checkpoint tensors and loss reports for 1 to 33 steps. In the bytecode
process it also checks the replay count, CUDA random generator state,
current stream and gradient recording. An injected warmup failure
checks that the original stream is restored and waits for the side
stream before the error reaches the caller.

```sh
cargo test --locked --test python cuda_graph_training -- --ignored --nocapture
```

Set `GOO_PRECISION=bf16` to exercise replay with autocast enabled.

## Prepare token IDs from bytes

Use `byte_sequences(data, device)` from [corpus.goo](src/corpus.goo)
to prepare a corpus of at least 17 bytes. It accepts all octets from
0 through 255. The original `sequences(ids, device)` function accepts
a list of `i32` IDs and still supports values outside that range.

The trainer keeps text and extracted JSON Lines records in packed
buffers. The [stream](src/stream.goo) retains one read plus the
unfinished group and its context. It slices each group on demand,
even when thousands of starts fit in one read. JSON Lines also
keeps the current decoded record.
The random sampler builds a single writable Python byte
array. PyTorch views a writable buffer as `uint8`, converts it once to
`torch.long` on the selected device and forms overlapping windows with
`unfold`. With the defaults, `N` bytes give a tensor of shape `(N - 16, 17)`
with strides `(1, 1)`. All of its windows share `8 * N` bytes of ID
storage. The ID tensor is independent of the staging buffer. Moving
Goo bytes to a native Python object and converting the dtype both
involve copies.

The [token benchmark](../token_windows/src/main.goo) compares the two
public functions on the same encoded data. Its timer includes expansion
into a list for the list path and conversion to a writable buffer for
the bytes path. After timing it verifies every token, the shape and the
storage size. To repeat the CPU measurement, run from the repository root.

```sh
cargo build --locked --release
GOO_MIB=4 GOO_ROUNDS=5 bun run scripts/benchmark_tokens.ts
```

One run with CPython 3.14 and PyTorch 2.15.0 used five fresh processes
per configuration, one PyTorch thread and a 4 MiB input. Peak RSS is
the highest process measurement, including imports and verification.

| Host | List median | Bytes median | List peak RSS | Bytes peak RSS |
| --- | ---: | ---: | ---: | ---: |
| CPython | 1,268.590 ms | 27.708 ms | 577.8 MiB | 576.5 MiB |
| Native | 648.174 ms | 30.450 ms | 593.1 MiB | 578.8 MiB |

These times cover token preparation only. The
[streaming benchmark](../../scripts/benchmark_streaming.ts) includes
the forward pass, backward pass and optimizer.

## Follow a batch

With the default model and batch settings, data flows through these steps.

- [corpus.goo](src/corpus.goo) turns bytes into token IDs. Overlapping
  rows contain 17 tokens. Each sampled row provides 16 inputs and 16
  labels shifted by one position.
- [batches.goo](src/batches.goo) keeps a shuffled group as a tensor
  view plus an index list. Each update gathers at most 16 rows.
  Before the first update it checks the fixed probe with the optional
  [tensors package](../../packages/tensors/README.md). Both inputs and
  labels must use `torch.int64`, have the same number of rows and 16
  columns and live on the model's device. This check preserves the
  original views and runs outside the training timer.
- [model.goo](src/model.goo) adds token and position embeddings, applies
  one four-head transformer layer with a width of 32 and projects to
  one score per token in the vocabulary. A triangular [attention mask](https://docs.pytorch.org/docs/stable/generated/torch.nn.modules.transformer.Transformer.html)
  prevents a position from seeing a future token. The
  [cross-entropy loss](https://docs.pytorch.org/docs/2.15/generated/torch.nn.CrossEntropyLoss.html)
  receives scores with the class dimension second.
- [main.goo](src/main.goo) samples batches of up to 16 rows. Each update clears
  gradients, runs [one or more forward and backward passes](src/accumulation.goo)
  and calls the optimizer once. The training step returns a detached loss.

## Scale a parameter gradient

The [model](src/model.goo) exposes a
[Goo callback](../../docs/python.md#pass-a-goo-callback-to-python) as a
PyTorch gradient hook. Pass the parameter whose gradient should change
and keep the handle until the last backward pass that needs the hook.

```rust
pub fn scale_gradient(parameter: PyObject, factor: float) -> PyObject {
  let scale = PyObject::callback((gradient: PyObject) => gradient * factor);
  parameter.register_hook(scale)
}
```

For example, after loading the compiled `byte_lm` module into Python,
scale the output weight's gradient for a single backward pass.

```python
handle = byte_lm.scale_gradient(model["head"].weight, 0.25)
try:
  byte_lm.loss_for(model, inputs, targets).backward()
finally:
  handle.remove()
```

PyTorch keeps the factor alive and calls Goo with the gradient tensor.
The hook returns a new tensor. Removing it affects subsequent backward
passes. The command-line trainer leaves gradients unchanged by default.

## Verify against PyTorch

The [Goo tests](src/checks.goo) check the target shift, causality and
parameter updates. The optional integration tests train on a temporary
UTF-8 corpus, reload checkpoints and compare the compiled module with a
[PyTorch reference](../../tests/byte_lm.py) for three AdamW steps on
the default model and five on the kernel model. They check logits,
losses, gradients and parameters. They also check the hook after garbage
collection on two backward passes, compare the unchanged bias gradient
and confirm that removal restores both gradients. The kernel model test builds the
extension in a temporary directory on Linux.

```sh
cargo test --locked --test python byte_lm_training -- --ignored --nocapture
GOO_DEVICE=cuda cargo test --locked --test python byte_lm_training -- --ignored --nocapture
```

Set `GOO_TEST_NATIVE=1` on Linux to repeat the same training run as a
native executable. The test compares its loss report and every saved
checkpoint tensor to the bytecode run on the selected device.

For the mixed-precision comparison, set `GOO_PRECISION=bf16`. The tests
also interrupt a forward pass and check that autocast exits and the
original exception reaches Python. The CUDA profiler checks the
actual storage formats used by all four differentiable launches.

```sh
OMP_NUM_THREADS=1 GOO_PRECISION=bf16 GOO_TEST_NATIVE=1 cargo test --locked --test python byte_lm_training -- --ignored --test-threads=1
GOO_DEVICE=cuda GOO_PRECISION=bf16 GOO_PROFILE=1 cargo test --locked --test kernels tensor_kernels -- --ignored --nocapture
```

The reference uses ordinary PyTorch operations and matches the Goo
[addition order](../../docs/kernels.md#sum-over-the-last-dimension)
for AdamW. Small differences in near-zero gradients can cause larger
differences in adaptive updates. The [clipped SGD comparison](../../tests/kernels.py)
uses PyTorch's built-in RMSNorm with its own reduction order. It also
checks every parameter after each of five steps. The optional CUDA
profile checks that each Goo forward and backward kernel ran once.

```sh
GOO_BENCHMARK=1 cargo test --locked --test kernels tensor_kernels -- --ignored --nocapture
GOO_DEVICE=cuda GOO_PROFILE=1 GOO_BENCHMARK=1 cargo test --locked --test kernels tensor_kernels -- --ignored --nocapture
```

The benchmark reuses a 16 by 16 token batch and times clearing gradients,
the forward pass, backpropagation and AdamW using the [kernel measurement
procedure](../../docs/kernels.md#verification-and-measurements). It excludes
sampling and reporting. The eager reference uses the same architecture
with `relu().square()` and PyTorch RMSNorm. In these local measurements
the extra dispatch cost outweighed the benefit of fusing small operations.

| Device | Compiled Goo extension | Eager PyTorch |
| --- | ---: | ---: |
| Ryzen 9 5900X, one CPU thread | 2.9834 ms | 2.7885 ms |
| NVIDIA RTX 3080 Ti | 3.3295 ms | 2.6105 ms |

You can also load the training code into an existing Python process as
a [compiled extension](../../docs/python.md#compile-a-python-extension).
The same reference compares its public entry points with PyTorch.

```sh
goo build workloads/byte_lm -t extension
python3 tests/byte_lm.py workloads/byte_lm/build/byte_lm.so
python3 tests/byte_lm.py workloads/byte_lm/build/byte_lm.so cuda
```

To run just the reference comparison on a compatible host, use the
matching interpreter for the bytecode version.

```sh
goo build workloads/byte_lm -t python
python3 tests/byte_lm.py workloads/byte_lm/build/byte_lm.pyc
```
