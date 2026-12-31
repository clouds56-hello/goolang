# Train a rotary decoder with a Python loader

Use this [Goo model](src/decoder.goo) with a Python data pipeline,
PyTorch autograd and a standard optimizer. The model accepts
`model(input_ids)`, `model(input_ids, attention_mask)` or `model(**batch)`.
Replace the model first or pair it with the [Goo training loop](../causal_epoch/README.md).
Both packages need a CPython host with PyTorch. To prepare the data,
train, validate and save a restart from Goo, run the
[training command](../rotary_train/README.md).

## Run a small training job

These commands use CPython 3.14 on Linux and reuse the environment's
PyTorch installation. Select the matching `--python-version` and wheel
filenames on another interpreter.

```sh
cargo build --release --locked
export CUDA_VISIBLE_DEVICES=""
mkdir -p target/rotary
for name in rotary_lm causal_epoch; do
  target/release/goo wheel workloads/$name --out-dir target/rotary
done
python3 -m venv --system-site-packages target/rotary/env
py=target/rotary/env/bin/python
"$py" -I -m pip install --no-index target/rotary/*-cp314-none-any.whl
git show f97736c:docs/targets.md > target/rotary/train.md
git show f97736c:docs/macros.md > target/rotary/held_out.md
for seed in 42 73 107; do
  "$py" -I examples/causal_epoch/host.py --rotary --seed "$seed" target/rotary/train.md target/rotary/held_out.md
done
```

For a [native extension](../../docs/python.md#compile-a-python-extension)
add `-t extension` to both wheel builds. Install the two matching
platform wheels into a fresh environment. On the test machine the
filename suffix was `-cp314-cp314-linux_x86_64.whl`.

The [sample](../../examples/causal_epoch/host.py) uses the same
DataLoader, padding, optimizer and accumulation as the recurrent
example. With `--rotary` it creates a 115,008-parameter Goo decoder.
The four epochs use 28,712 training targets each. Every evaluation
uses 4,868 next-byte targets from a second document. The following
results matched to the displayed precision on both installed hosts
using PyTorch 2.15.0 and one CPU thread.

| Seed | Initial validation loss | Epoch 4 validation loss | Correct after epoch 4 |
| ---: | ---: | ---: | ---: |
| 42 | 5.758929 | 2.878458 | 1,264 |
| 73 | 5.733119 | 2.912390 | 1,199 |
| 107 | 5.775988 | 2.905554 | 1,160 |

Loss is mean cross-entropy in nats per target. This test uses
short windows on two project documents. It shows the training
path works on this data. Assess other domains and longer contexts
on a representative validation set.

## Use the model in an existing client

```python
import torch
import rotary_lm

model = rotary_lm.make_decoder(256, width=64, heads=4, layers=2)
batch = {
  "input_ids": torch.tensor([[1, 2, 3, 4], [0, 6, 7, 8]]),
  "attention_mask": torch.tensor([[1, 1, 1, 1], [0, 1, 1, 1]]),
}
scores = model(**batch)
assert scores.shape == (2, 4, 256)
assert scores[1, 0].count_nonzero().item() == 0
scores[:, -1].sum().backward()
assert model.tokens.weight.grad is not None
```

`make_decoder` requires `vocab_size` of at least two. The defaults
are `width=64`, `heads=4`, `layers=2`, `ff_width=128`,
`max_length=512`, `compact_attention=False`, `kv_heads=0`,
`checkpoint_blocks=False`, `tie_embeddings=False`, `rms_norm_eps=1e-5`,
`rope_theta=10000.0`, `padding_idx=-1` and `lora_rank=0`. The normalization
epsilon must be positive and the rotary base at least one.
Both must be finite. An in-range `padding_idx` suppresses lookup
gradients for that row. A shared output head may still update it.
The default disables this special row.
Give each query head the same even number of coordinates.
All sizes must be positive. Move the whole module to the chosen
device and dtype before constructing an optimizer. Use the module's
call interface for hooks. The blocks group registered children and
the [Goo code](src/block.goo) calls their projections directly.

- `input_ids` is a dense int64 matrix with positive batch and time
  dimensions. Keep every ID in range, including at padded positions.
  Time includes padding and must fit `max_length`.
- For plain causal attention, omit the mask or pass `attention_mask=None`.
  For padding use a bool, int32 or int64 matrix of zeros and ones
  with the same shape as the input IDs.
  Keep inputs on the model device. A one marks a real token. Rows
  have independent [positions](src/positions.goo) counted from zero.
  The attention mask hides padding and all later keys. Padded logits
  are zero even on a fully padded row.
- The output holds raw next-token scores at every position. The
  [epoch loop](../causal_epoch/README.md#replace-an-epoch) shifts
  labels once and skips a prediction when either endpoint is padded.
  It requires at least one scored target per optimizer update.
- By default the masked path allocates a dense attention mask of shape
  `[batch, 1, time, time]`. Token and mask checks can synchronize
  the device. Omit the mask when all tokens are valid to use PyTorch's
  causal SDPA path without building that mask.

For several CPU workers, [train on disjoint input streams](../causal_epoch/README.md#train-on-uneven-worker-inputs).
The parallel loop supports grouped heads, tied weights, chunked
projection and recomputation with the same decoder.

## Transfer a local Llama model

When an existing Python project already uses
[Transformers LlamaForCausalLM](https://huggingface.co/docs/transformers/model_doc/llama#transformers.LlamaForCausalLM),
pass its configuration and full in-memory weights. Keep the
original config and tokenizer. To run the whole experiment
with the [Goo command](../rotary_train/README.md#fine-tune-local-llama-weights),
save the configuration and state dictionary together or
[use a local model directory](#load-a-local-llama-directory).
Both copies of the weights must fit
on the same device during transfer.

```python
import torch
import rotary_lm

# source is the project's existing LlamaForCausalLM.
net = rotary_lm.from_llama(source.config.to_dict(), source.state_dict(),
  compact_attention=True, checkpoint_blocks=True)
optimizer = torch.optim.AdamW(net.parameters(), lr=1e-4)
# Run the existing loader and optimizer or call causal_epoch.train_epoch.
source.load_state_dict(rotary_lm.llama_state_dict(net), strict=True)
```

The new module starts in training mode and returns logits directly.
Call `net.eval()` for inference. The [converter](src/llama.goo)
copies the weights, rearranges query and key coordinates per head,
and restores shared embeddings. It preserves the weight dtype and
device. Updates on either side are independent. Export makes
another copy and reverses the permutation. Rebuild the optimizer
after a transfer. To resume an interrupted Goo run with optimizer
state and data progress, use the [training checkpoint](../rotary_train/README.md).

- Use a dense, bias-free SiLU decoder with full causal attention,
  zero attention dropout and ordinary unscaled rotary positions.
  Each query head needs `hidden_size / num_attention_heads`
  coordinates, an even number. Grouped and single KV heads work.
  Scaled or partial rotary positions, sliding windows, independent
  head widths and quantized weights are outside this interface.
- Supply a single unsharded state dictionary of detached FP32,
  BF16 or FP16 tensors on one CPU or CUDA device. Every expected
  key must be present, with the correct shape and finite values.
  A tied `lm_head.weight` may be absent or the same matrix view as
  `model.embed_tokens.weight`. All other weights need their own
  storage. Export always supplies both vocabulary keys.
- Use a mask to skip padding. For a direct comparison with the
  Python model, set `position_ids=(mask.long().cumsum(-1) - 1).clamp_min(0)`
  and compare scores only where the mask is true. Goo zeros padded
  scores. Its context length includes the padded columns.

The [runnable example](../../rfcs/0239-llama-weight-transfer.md#guide)
creates a small model locally. The rotary wheel still requires
only PyTorch. In an environment with the wheel and Transformers
installed, run this optional [comparison](../../tests/llama_transfer.py)
from the repository root.

```sh
HF_HUB_OFFLINE=1 python3 -I tests/llama_transfer.py installed
CUBLAS_WORKSPACE_CONFIG=:4096:8 HF_HUB_OFFLINE=1 python3 -I tests/llama_transfer.py installed --cuda
```

With Transformers 5.27.1 and PyTorch 2.15.0, both hosts reproduced
all weights exactly in FP32, BF16 and FP16. The FP32 test took a
local optimizer step in Python, transferred the model and compared
two more AdamW updates with fresh optimizers. It used two layers,
width 48, four query heads and one, two or four KV heads.

| Device | Largest absolute logit error | Largest absolute gradient error | Largest absolute weight error |
| --- | ---: | ---: | ---: |
| CPU | 1.79 × 10⁻⁷ | 2.16 × 10⁻⁷ | 2.35 × 10⁻⁷ |
| RTX 3080 Ti | 1.79 × 10⁻⁷ | 4.27 × 10⁻⁷ | 2.83 × 10⁻⁷ |

All six greedy continuation tokens matched with and without the
Goo KV cache. These checks use small locally trained models.
They do not establish support for arbitrary Llama variants.

## Load a local Llama directory

When you already have a [Transformers checkpoint](https://huggingface.co/docs/transformers/v5.6.2/en/models),
install [safetensors](https://huggingface.co/docs/safetensors/en/index)
alongside PyTorch. Point Goo at a local folder containing `config.json`.

```python
from pathlib import Path
import rotary_lm

model = rotary_lm.from_llama_dir(Path("my_model"), checkpoint_blocks=True)
rotary_lm.move_decoder(model, "cuda")
```

The default model is on CPU in the original dtype. Omit the last
line for CPU training. For an FP16 or BF16 base, convert to FP32
with `model.float()` before using the default AdamW configuration.
Use `compact_attention=True` to compact padded batches. The same
[Llama settings and coordinate mapping](#transfer-a-local-llama-model)
apply as for imported Python weights.

- Supply either `model.safetensors` or `model.safetensors.index.json`
  with a `weight_map` referring to sibling safetensors files.
  Goo checks each tensor against the index, expected projections,
  shape and dtype. For tied vocabularies it accepts an omitted
  output weight or a second equal copy.
- The [reader](src/safetensors.goo) opens one file at a time
  and copies weights into independent storage. Source files stay
  unchanged after training. Allow room for the full decoder and
  tensor conversion. Moving to FP32 can require additional memory.
- Files must be available locally. For a cache with links to
  blobs outside the directory, first materialize the model files
  as regular siblings. The loader never fetches a model or runs
  model code. The optional Python reader is needed only for this
  format. Other imports still require only PyTorch.
- Keep the tokenizer with the original Python project.
  [Train directly from this directory](../rotary_train/README.md#start-from-a-local-directory)
  or attach [saved adapters](#save-adapters-separately) in Python.

The [optional comparison](../../tests/llama_directory.py) creates
small local Transformers models. It checks source lifetime, all
weights, logits and backpropagation. With PyTorch 2.15.0,
Transformers 5.27.1 and safetensors 0.8.0, maximum absolute FP32
logit error was below 1.2 × 10⁻⁷ on CPU and CUDA. The largest
BF16 error was 0.00390625. Both wheel formats passed on CPU.

```sh
HF_HUB_OFFLINE=1 python3 -I tests/llama_directory.py installed
CUBLAS_WORKSPACE_CONFIG=:4096:8 HF_HUB_OFFLINE=1 python3 -I tests/llama_directory.py installed --cuda
```

## Export a local Llama directory

Save a dense decoder in a fresh directory. Install
[safetensors](https://huggingface.co/docs/safetensors/api/torch)
in the same Python environment. The
[writer](src/llama_export.goo) produces the decoder configuration
and weights. Keep using your project's own tokenizer, start and stop
IDs, prompt template and generation settings.

```python
import rotary_lm
from transformers import LlamaForCausalLM

model = rotary_lm.make_decoder(83, width=32, heads=4, kv_heads=2, tie_embeddings=True)
rotary_lm.save_llama_dir(model, "decoder", max_shard_bytes=16384)
restored = rotary_lm.from_llama_dir("decoder")
python_model = LlamaForCausalLM.from_pretrained("decoder", local_files_only=True, dtype="auto")
```

For an adapted model, pass `rotary_lm.merge_lora(model)` first.
Use the [training command](../rotary_train/README.md#export-a-local-model)
to merge and export a saved run. The context length in the
directory is the decoder's current maximum. Start and stop IDs
are null. The embedding padding index is preserved.

- The parent directory must exist. The destination must be new.
  The writer stages private files beside it and publishes the
  whole directory after all writes succeed.
- The default limit is 5,000,000,000 tensor bytes per file.
  Adjust `max_shard_bytes` for different storage limits.
  Headers and the index add overhead. A single oversized tensor
  gets its own file. Shared embeddings are stored once.
- Files keep the FP32, BF16 or FP16 dtype. The writer converts
  one group to CPU storage at a time. Budget separately for
  merging adapters and converting individual matrices.

The [directory test](../../tests/llama_directory_export.py)
reopened single-file and sharded outputs in Goo and Transformers.
Every tensor matched exactly in the three dtypes. Six FP32 greedy
tokens matched with the cache enabled and disabled. Maximum
absolute FP32 logit error was 6.26 × 10⁻⁷ on CPU and 4.77 × 10⁻⁷
on CUDA. These checks run with the optional
[directory comparison](#load-a-local-llama-directory).

## Train low-rank adapters

Start with `make_decoder` or [a local Llama model](#transfer-a-local-llama-model).
[LoRA](https://arxiv.org/abs/2106.09685) freezes the base and learns a
pair of small matrices for each selected projection. Attach them
before creating the optimizer. Start with the same vocabulary,
tokenizer and masking convention as the base.

```python
import torch
import causal_epoch
import rotary_lm

net = rotary_lm.make_decoder(83, width=32, heads=4, kv_heads=2)
rotary_lm.add_lora(net, rank=4, alpha=8.0)
params = [p for p in net.parameters() if p.requires_grad]
optimizer = torch.optim.AdamW(params, lr=0.001)
ids = torch.tensor([[2, 4, 3, 8, 6], [11, 17, 23, 1, 9]])
stats = causal_epoch.train_epoch(net, optimizer, [{"input_ids": ids}])
plain = rotary_lm.merge_lora(net)
torch.testing.assert_close(plain(ids), net(ids), atol=1e-5, rtol=1e-4)
```

`add_lora` changes the given model in place and returns it.
Clear outstanding gradients first. The default targets are
`["q_proj", "v_proj"]` in every block. Also available are `k_proj`,
`out_proj`, `gate_proj`, `up_proj` and `down_proj`. Give each name
once. Choose a positive rank no larger than the smallest input or
output dimension among these projections. Grouped key and value
projections can be narrower than the hidden state.

The new parameters `lora_a` and `lora_b` have shapes `[rank, in]`
and `[out, rank]`. The residual is scaled by `alpha / rank`, which
defaults to one. The second matrix starts at zero, so attaching
adapters preserves the initial predictions. The same parameters
work with compact attention, block recomputation, chunked loss and
cached generation.

For a full checkpoint, save `net.config` and `net.state_dict()`.
`make_decoder(**config)` reconstructs the selected layers using
`lora_rank`, `lora_alpha` and `lora_targets`. Use `move_decoder`
after assigning weights and before rebuilding the optimizer with
the same trainable parameters. Set `checkpoint_blocks` separately
on restore.

`merge_lora` makes a separate trainable decoder. Budget for both
models. It computes `W + (alpha / rank) B A` in at least FP32 and
converts the result to the base dtype. Small rounding differences
are expected. Call `llama_state_dict(plain)` to export a merged
model, then load it into a compatible Python decoder. The original
adapters and optimizer remain available for further training.

On a four-block FP32 model with width 64, feed-forward width 128,
four query heads, two KV heads and a shared 16,384-token vocabulary,
[one AdamW update](../../tests/rotary_lora.py) gave the same counts
on CPU and CUDA.

| Training mode | Trainable elements | AdamW first and second moments |
| --- | ---: | ---: |
| Full model | 1,196,608 | 9,572,864 bytes |
| Rank 4 on query and value | 3,584 | 28,672 bytes |

These counts exclude gradients, step counters, frozen weights and
activations. They do not predict peak device memory. The
[Transformers check](../../tests/llama_transfer.py) also trains
query, key and value adapters using an independent matrix
parameterization, compares gradients and loads the merged weights
into a fresh Python model for generation.

## Save adapters separately

Keep a copy of the original base. After training, save the factors
with `lora_state_dict`. To load them, construct the same dense
decoder, with the same weights and dtype. For example, keep the
bundle used to [transfer a Llama model](#transfer-a-local-llama-model).

```python
torch.save(rotary_lm.lora_state_dict(net), "adapter.pt")
state = torch.load("adapter.pt", map_location="cpu", weights_only=True)
base = rotary_lm.from_llama(source.config.to_dict(), source.state_dict())
restored = rotary_lm.load_lora(base, state)
plain = rotary_lm.merge_lora(restored)
```

Here `source` still has the original weights. If the training run
converted the base to FP32 first, make that conversion again before
calling `load_lora`. A different context limit, device, compact
attention setting or choice of block recomputation is fine.
See the [standalone example](../../rfcs/0244-rotary-adapter-state.md#guide)
for a decoder created directly in Goo.

`load_lora` checks the base by content, checks each factor and then
attaches copies to the given decoder in place. It returns the same
module. Create the optimizer afterwards. The file contains the
projection names, rank, scale numerator, base digest and detached
CPU factors. For an exact restart, save optimizer state and data progress
as well, or use the [training command](../rotary_train/README.md#resume-low-rank-adapter-training).

The [file check](../../tests/rotary_adapter_state.py) on the
four-block model above wrote 19,699 bytes for the adapter,
including 14,336 bytes of factors. The full state and configuration
occupied 4,819,009 bytes. Archive overhead can vary with PyTorch.
The digest requires a scan of the frozen weights. It detects a
wrong base but cannot establish who created the file. Load only
trusted files.

## Share vocabulary weights

Pass `tie_embeddings=True` to use the same matrix for token
lookup and output prediction. The matrix starts with the output
layer's initialization. Both paths contribute to a single gradient
and AdamW updates it once. This changes model capacity and can
change the loss, even with the same seed.

```python
import torch
import rotary_lm

model = rotary_lm.make_decoder(16384, tie_embeddings=True)
device = "cuda" if torch.cuda.is_available() else "cpu"
rotary_lm.move_decoder(model, device)
assert model.tokens.weight is model.head.weight
optimizer = torch.optim.AdamW(model.parameters())
```

Use `move_decoder` after dtype conversions or assigning a state
dictionary and before constructing an optimizer. It moves the
model in place, restores sharing from the output weight and
returns the model. Direct PyTorch conversions can replace a
parameter. Even two objects over the same storage accumulate
gradients separately. Forward and generation reject a broken tie.

Both `tokens.weight` and `head.weight` appear in the saved
state. Keep the shared storage intact and rebuild from `model.config`.
The [trainer](../rotary_train/README.md#share-vocabulary-weights)
checks the two views before installing saved weights.

With 16,384 tokens, width 64 and two layers, the [storage test](../../tests/rotary_tying.py)
measured the following after one CPU AdamW step on each host.
File size includes the configuration, FP32 weights and optimizer
state written by `torch.save` with PyTorch 2.15.0.

| Weights | Parameters | Moment bytes | File bytes |
| --- | ---: | ---: | ---: |
| Separate | 2,179,392 | 17,435,136 | 26,177,127 |
| Tied | 1,130,816 | 9,046,528 | 13,593,267 |

Sharing saved 4 MiB of weights and 8 MiB of AdamW moments. It also
saves one 4 MiB gradient while gradients are live. Serialization
overhead can vary. See [RFC 0237](../../rfcs/0237-rotary-weight-tying.md).

## Share keys and values across query heads

Set `kv_heads` when creating a new decoder. With eight queries
and two key/value heads, consecutive groups of four queries use
the same keys and values.

```python
model = rotary_lm.make_decoder(32768, width=256, heads=8, kv_heads=2,
  layers=4, ff_width=512)
assert model.blocks[0].q_proj.weight.shape == (256, 256)
assert model.blocks[0].k_proj.weight.shape == (64, 256)
```

- Choose a positive divisor of `heads`. One key/value head shares
  a single pair across all queries. Zero or omission uses the
  full query count. An explicit full count produces the same
  model, initial weights and configuration as the default.
- Grouped attention changes the shapes of `k_proj` and `v_proj`.
  Train with the chosen count and keep that count when loading
  weights. Smaller models can behave differently. Keep `heads`,
  `width` and rotary position rules unchanged.
- By default the [attention block](src/block.goo) passes grouped
  keys and values directly to PyTorch with `enable_gqa=True`. Use a
  PyTorch build and device that support this option. Kernel
  choice, temporary expansions and total peak memory depend on
  the backend. The default path uses ordinary attention.
- This setting works with compact attention and chunked loss.
  See [cache measurements](#measure-grouped-caches) and
  [RFC 0234](../../rfcs/0234-grouped-query-attention.md).

## Train with Goo kernels

The [training step](../../examples/llama_step.goo) builds a two-layer
decoder with four query heads, two KV heads and a SwiGLU feed-forward
layer. It runs next-token cross-entropy, backward and AdamW from Goo.
Install [PyTorch and TileLang](../../docs/tilelang.md#try-it) in the
same environment. From the repository root, build all three modules for
the same interpreter.

```sh
export GOO_PYTHON="$(command -v python3)"
goo build workloads/rotary_lm --out-dir target/llama
goo build examples/transformer_kernels --out-dir target/llama
goo build examples/llama_step.goo --out-dir target/llama
python3 target/llama/llama_step.pyc
```

You can also change a live model, including one loaded with
`from_llama` or `from_llama_dir`. Put the compiled modules on
`sys.path` and keep the optimizer you already created.

```python
import rotary_lm
from transformer_kernels import FlashAttention, SwiGLU

rotary_lm.set_kernels(model, attention=FlashAttention.apply, swiglu=SwiGLU.apply)
rotary_lm.set_kernels(model, swiglu=SwiGLU.apply)  # Restore PyTorch attention.
rotary_lm.set_kernels(model)  # Restore both PyTorch operations.
```

Each call replaces the pair. Omitted arguments and `None` select the
defaults. Both entries must be callable or `None`. The selection stays
out of the configuration, registered children and `state_dict()`. Set
it again on a newly constructed model. Checkpoint replay uses the pair
selected during the original forward pass.

- `attention(q, k, v, True)` handles full causal sequences without an
  explicit mask, including cache prefill. It receives compact K and V
  and returns the query shape. [Grouped reads](../../docs/tilelang.md#share-key-and-value-heads)
  let adjacent queries share one KV head. A remaining padding mask or
  an incremental cache read uses PyTorch SDPA. This avoids compiling
  a new attention kernel for each growing cache length.
- `swiglu(gate, up)` receives the separate projection results, including
  in cached decoding. It returns `silu(gate) * up` with the same shape.
  Both [Goo operations](../../examples/transformer_kernels/src/autograd.goo)
  support first-order gradients in FP32, FP16 and BF16. Their first
  call for a new layout can compile a kernel. Use the PyTorch defaults
  for FP64 or higher derivatives.

### Compare with Transformers

With Transformers installed, the [offline check](../../tests/llama_transfer.py)
creates local Llama weights, imports them into Goo and runs one
checkpointed AdamW update on two sequences of 64 tokens. It compares
all parameter gradients, the exported weights and three greedy tokens
per sequence against full recomputation. It downloads no model.

```sh
HF_HUB_OFFLINE=1 python3 -I tests/llama_transfer.py target/llama --kernels
CUBLAS_WORKSPACE_CONFIG=:4096:8 HF_HUB_OFFLINE=1 python3 -I tests/llama_transfer.py target/llama --kernels --cuda
```

Both the bytecode and native extension produced the same maximum
absolute errors with PyTorch 2.15.0, Transformers 5.27.1 and TileLang
0.1.16. The FP32 CUDA matrix products use TF32 inputs.

| Device | Logits | Loss | Gradients | Updated weights | Cached tokens |
| --- | ---: | ---: | ---: | ---: | ---: |
| CPU | 4.17 × 10⁻⁷ | 0 | 3.73 × 10⁻⁸ | 1.19 × 10⁻⁷ | 6 of 6 |
| RTX 3080 Ti | 6.29 × 10⁻⁴ | 1.96 × 10⁻⁵ | 4.62 × 10⁻⁵ | 8.69 × 10⁻⁵ | 6 of 6 |

### Training time and memory

On the RTX 3080 Ti, the largest benefit was memory. We compared the same
four-layer decoder with width 256, eight query heads, two KV heads, a
768-wide feed-forward layer and a vocabulary of 512. Each run used
FP32 parameters, BF16 autocast, batch size one and AdamW at 0.0003.
The [optional runtime](../../docs/tilelang.md#optional-cuda-launch-helper)
was installed. After four warmup steps we timed 32 complete eager
updates, synchronizing at the boundaries. Values are medians of six
runs with rotating order and peak PyTorch allocations in MiB.

| Tokens | PyTorch operations | Goo SwiGLU | Goo SwiGLU and attention |
| --- | ---: | ---: | ---: |
| 2,048 | 9.87 ms · 160.6 MiB | 11.14 ms · 147.6 MiB | 11.07 ms · 143.6 MiB |
| 8,192 | 18.12 ms · 500.9 MiB | 17.79 ms · 452.9 MiB | 17.81 ms · 436.9 MiB |

The two kernels saved 64 MiB at 8,192 tokens. Step times overlapped
across runs on this shared host. PyTorch remains the default. Measure
with your sequence lengths, head counts and device before switching.

## Train with compact attention

For long padded batches try `compact_attention=True`. The
[layout code](src/layout.goo) leaves right-padded rows in place.
For left padding or gaps it moves real tokens to the start of
each row in their original order, runs causal attention, then
restores the original columns. Every real query can see itself
and the real keys before it. Padding never contributes to a
returned score or gradient. Adjacency for label shifting still
refers to the original columns.

```python
import torch
import rotary_lm

model = rotary_lm.make_decoder(256, max_length=4096, compact_attention=True)
ids = torch.tensor([[5, 2, 7, 0], [0, 4, 0, 9], [0, 0, 0, 0]])
scores = model(ids, ids != 0)
assert scores.shape == (3, 4, 256)
assert not scores[ids == 0].any()
```

This avoids an explicit square mask in the forward pass. It
still computes padded positions. The [profile](../attention_profile/README.md)
measures forward and backward time and peak memory for both
layouts. Device synchronization and reordering can cost more
than the savings at short lengths. PyTorch chooses the kernels
and may still use quadratic memory.

The model accepts the same weights in either mode. Save
`model.config` with the weights to reproduce the choice. Different
kernels can round differently. Hooks on the embedding and blocks
can see reordered columns. Prompt handling and caching in
[generate](#generate-from-padded-prompts) are unchanged.

## Recompute block activations

Pass `checkpoint_blocks=True` when the saved tensors from the
decoder blocks are filling device memory. Both the normal forward
call and `forward_hidden` use PyTorch's non-reentrant activation
checkpointing, once per block. Backward runs parts of each block
again. The [profile](../loss_profile/README.md#measure-activation-checkpointing)
compares peak memory and time per optimizer step.

This works with frozen input embeddings, `torch.autograd.grad`,
autocast, grouped heads, compact attention and chunked loss. The
block list must be in training mode with gradients enabled.
`model.eval()`, `torch.no_grad()` and cached generation bypass
checkpointing. Saved weights and `model.config` are unchanged.
Pass the flag again when rebuilding a model for further training.

PyTorch preserves the torch RNG streams on CPU and the input
device during replay. Keep the weights, precision settings and
inputs stable between forward and backward. Projection hooks
can run twice, or just once if replay stops early. Avoid stateful
changes in those hooks and random draws from other generators.

## Project hidden states

Call `model.forward_hidden(input_ids=ids, attention_mask=mask)` to
get the final normalized hidden states at their original positions.
As with `model(ids)`, omit `attention_mask` for an unpadded batch.
Padded states are zero. Pass a matrix with `width` columns to
`model.project(states)` to apply the same registered output layer.
These calls add no parameters or checkpoint keys. The ordinary
`model(ids, mask)` still returns all scores.

The [epoch loop](../causal_epoch/README.md#score-token-positions-in-chunks)
can split this projection across positions, run backward on each
piece and send the combined gradient through the decoder. A
[profile](../loss_profile/README.md) compares peak memory and
timing for three projection sizes.

## Move weights between the two hosts

Construct a fresh decoder with the saved configuration so every
captured projection belongs to the new module. The following
example continues with the FP32 CPU model above.

```python
torch.save({"config": model.config, "weights": model.state_dict()}, "rotary.pt")
data = torch.load("rotary.pt", map_location="cpu", weights_only=True)
restored = rotary_lm.make_decoder(**data["config"])
restored.load_state_dict(data["weights"])
restored.eval()
with torch.no_grad():
  torch.testing.assert_close(restored(**batch), model(**batch))
```

Keep `model.config` and registered child identities intact.
Replacing a captured module or deep-copying the whole model can
leave the callback attached to the old children. To resume training,
also save optimizer, data and random generator state for your
pipeline. The existing [byte trainer](../byte_lm/README.md) has a
separate model architecture and its own file formats.

## Generate from padded prompts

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

Use `rotary_lm.generate(model, input_ids, attention_mask=None,
max_new_tokens=32, use_cache=True)`. It returns an independent
int64 matrix on the model device, with the exact input columns
followed by that many greedy predictions by default. Zero requests a copy.
All prompt IDs, including padding, must be in range. Each row needs
at least one present token. Use a dense Boolean, int32 or int64
binary mask or omit it for an unpadded batch.

The [Goo implementation](src/generation.goo) moves padding to the
left internally, keeping real tokens in order. You can also supply
right-padded rows and interior gaps. Rotary positions count real
tokens starting at zero. The prompt width must fit `max_length`.
Generation can continue past that limit. As the window slides it
uses the latest `max_length` real tokens in each row.

Use `rotary_lm::generation::generate` from Goo. It returns
`Result<PyObject, str>`. The [profiling command](../generation_profile/src/main.goo)
is a complete Goo caller. Use the original modules and configuration
from `make_decoder`. Generation calls their registered layers directly
and bypasses the root forward callback. The call uses evaluation mode
with gradients and autocast off and leaves the original per-module
training flags, gradients and generators intact.

### Sample a continuation

Append `temperature`, `top_k`, `seed` and `stop_id` to the existing
arguments, or pass them by name.

```python
result = rotary_lm.generate(
  model, ids, mask, max_new_tokens=12, temperature=0.8, top_k=8, seed=73, stop_id=10,
)
```

A temperature of zero or `top_k=1` gives the first maximum. At a
positive temperature, `top_k=0` samples from every token. A positive
`top_k` restricts sampling to that many highest scores, up to the
vocabulary size. The default seed is 42. Each request has a private
generator. A repeatable sample needs the same model, batch, software,
device and generation settings.

The default `stop_id=-1` uses the whole token budget. With a vocabulary
ID, each row stops at the first **generated** occurrence. Finished
rows emit the same ID while other rows continue. The shared result
ends when the last row finishes or the budget runs out. The
[sampling tests](../../tests/rotary_sampling.py) check different stop
times against an unpadded PyTorch loop. For bytes, the
[training command](../rotary_train/README.md#generate-from-saved-weights)
also accepts a saved model and a binary prompt.

### Compare full and cached decoding

The [cache](src/cache.goo) stores rotated keys and values for this
request. After the first pass, each new query sees the previous
real keys and itself. The first eviction ends reuse because deeper
layers may still depend on the evicted token. `use_cache=False`
recomputes every prefix. Different projection and attention shapes
can round logits differently and change a prediction near a tie.

Run these commands from the repository root. CPU is the default.
For GPU timings set `GOO_DEVICE=cuda` with one visible CUDA device.

```sh
target/release/goo run workloads/generation_profile -t python -- rotary
target/release/goo run workloads/generation_profile -t native -- rotary
```

Each FP32 request generates 32 tokens per row for two prompts,
one at the listed width and the other half as long. The decoder
has four layers, four heads, width 64 and a 256-token vocabulary.
The benchmark warms up each path, checks every ID, alternates
timing order and reports the median and range of five complete
requests. It includes allocation and the prompt pass. GPU timings
synchronize before and after the request.

On one Ryzen 9 5900X thread with CPython 3.14 and PyTorch 2.15.0,
the following medians count new tokens per second across both rows.

| Prompt width | Context | Cache KiB | Bytecode full | Bytecode cached | Native full | Native cached |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 8 | 1,056 | 156 | 824.7 | 1,258.5 | 796.3 | 979.4 |
| 128 | 1,056 | 636 | 338.4 | 1,197.1 | 327.8 | 955.4 |
| 512 | 1,056 | 2,172 | 63.1 | 686.1 | 53.1 | 534.4 |
| 1,024 | 1,056 | 4,220 | 19.5 | 381.0 | 18.8 | 291.5 |
| 60 | 64 | 256 | 631.0 | 655.9 | 523.7 | 525.2 |

Cache storage counts only the key and value buffers. Multiply
`2 × layers × rows × stored_width × slots × bytes per element`,
where `slots = min(max_length, prompt_width + max_new_tokens - 1)`.
For the default model `stored_width = width`. With grouped attention,
`stored_width = kv_heads × (width / heads)`.
A request that cannot reuse any projections skips those buffers.
With a context of 64 and a prompt of 60, the two timing ranges
overlapped on each host.

The same small model on a shared RTX 3080 Ti showed no consistent
cache advantage. At width 1,024, bytecode measured 457.0 full and
530.4 cached tokens/s. Native measured 438.2 and 407.5. All five
prompt sizes had overlapping timing ranges on each host. Measure
again for the actual model, batch size and device.

The [generation checks](../../tests/rotary_generation.py) compare
every step to a separate row-wise decoder, including after eviction.
On the tested CPU and GPU the largest absolute FP32 score errors
were 7.16 × 10⁻⁷ and 4.77 × 10⁻⁷, respectively. IDs matched. Both
hosts also recovered from interrupted evaluation and projection,
then took the same AdamW step as a control model. See
[RFC 0223](../../rfcs/0223-rotary-generation.md).

### Measure grouped caches

Append a key/value head count of 4, 2 or 1 to the rotary
[benchmark](../generation_profile/src/main.goo). This run used
the same prompt widths, five timed requests per configuration,
PyTorch 2.15.0, one Ryzen 9 5900X thread and a shared RTX 3080 Ti.
The [client](../../tests/rotary_generation.py) checked the actual
storage and reuse of all eight buffers for the 1,024-column case.
The table shows that case, with 1,055 cache slots per row. Each
throughput column measures the median new tokens per second with
caching, summed across both rows.

```sh
for heads in 4 2 1; do
  target/release/goo run workloads/generation_profile -t python -- rotary "$heads"
  target/release/goo run workloads/generation_profile -t native -- rotary "$heads"
done
```

| KV heads | Cache KiB | CPU bytecode | CPU native | CUDA bytecode | CUDA native |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 4 | 4,220 | 521.7 | 413.0 | 749.8 | 558.3 |
| 2 | 2,110 | 521.7 | 436.3 | 640.8 | 593.5 |
| 1 | 1,055 | 500.1 | 432.8 | 734.9 | 507.7 |

One KV head reduced cache storage by 75%. There was no consistent
speedup. Each row uses a different model initialized from the same
seed. For each model the cached and uncached paths agreed on every
generated ID. This timing test makes no claim about language quality.

## Verify on CPU or CUDA

Run the optional checks from the repository root. Use a fresh
shell with a visible GPU for the second command. `GOO_TEST_NATIVE=1`
enables both hosts on supported Linux systems.

```sh
GOO_TEST_NATIVE=1 cargo test --release --locked --test rotary -- --ignored --nocapture --test-threads=1
GOO_DEVICE=cuda GOO_TEST_NATIVE=1 cargo test --release --locked --test rotary -- --ignored --nocapture --test-threads=1
```

The [independent reference](../../tests/rotary_reference.py) removes
padding, evaluates one row at a time, rotates complex numbers and
computes the attention weights explicitly. The [client](../../tests/rotary_decoder.py)
checks future-token isolation, invalid inputs, all-padding gradients,
hooks, state transfer and three AdamW updates with 21 parameter
tensors. After switching hosts in either direction, the fourth update
matched the uninterrupted run exactly on the same device.

| Device | Largest absolute FP32 gradient error | Largest absolute FP64 gradient error | BF16 logits relative error | Largest BF16 gradient relative error |
| --- | ---: | ---: | ---: | ---: |
| CPU | 7.74 × 10⁻⁹ | 1.73 × 10⁻¹⁷ | 0.30% | 0.82% |
| RTX 3080 Ti | 1.12 × 10⁻⁸ | 2.78 × 10⁻¹⁷ | 0.31% | 0.87% |

The first two columns use width 24 and three heads. The last
two compare a width 64 model under BF16 autocast with the FP32
reference on one padded batch. Each relative error divides the
L2 norm of the difference by the reference tensor's L2 norm.
The GPU tests enable deterministic algorithms. These measurements
describe the tested shapes and versions. See
[RFC 0220](../../rfcs/0220-rotary-decoder.md) for the full contract.
