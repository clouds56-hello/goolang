# Measure vocabulary projection memory

Choose a projection size for the [rotary trainer](../rotary_train/README.md#bound-output-memory).
The [profile](src/main.goo) times a complete training step through
the same [Goo loop](../causal_epoch/README.md#score-token-positions-in-chunks)
on one fixed batch. It reads the [epoch report](../causal_epoch/README.md#read-epoch-reports-in-goo)
to check the target count, one optimizer update and the loss on
every repetition. Each position sees every vocabulary entry.
A chunk of 64 at vocabulary 65,536 creates a 16 MiB FP32 score
matrix. Scoring all 1,024 targets at once takes 256 MiB just for
the shifted scores.

## Run locally

Use CPython with PyTorch. Run each case in a fresh process from
the repository root. The native executable requires Linux, Clang
and matching CPython development headers.

```sh
cargo build --locked --release
mkdir -p target/profiles
target/release/goo build workloads/loss_profile -t python -o target/profiles/loss.pyc
target/release/goo build workloads/loss_profile -t native -o target/profiles/loss
export GOO_DEVICE=cpu OMP_NUM_THREADS=1 MKL_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
for size in 0 256 64; do
  python3 -I target/profiles/loss.pyc 65536 512 "$size"
  target/profiles/loss 65536 512 "$size"
done
```

Set `GOO_DEVICE=cuda` and repeat the loop to measure on the first
visible GPU. The arguments are vocabulary size, target positions
per row and chunk size. Zero selects the dense path. Start with a
smaller vocabulary or shorter context when memory is limited.
Two rows of `context + 1` IDs supply `2 × context` shifted targets.

## What the numbers mean

The FP32 model has two layers, width 64, four heads and feed-forward
width 128. Both rows have a full attention mask and use compact
attention. Seed 42 fixes the batch and initialization on a given
device. AdamW has learning rate zero so all iterations compute
the same objective and still update optimizer state. Each step
includes the forward pass, loss, backward, normalization, norm
check, AdamW and gradient cleanup. After two warmups, the command
reports the median and range of five steps. GPU times include a
synchronization at the end of each step.

On CPU the peak is Linux process RSS, including imports, warmups
and retained allocator pages. On CUDA it is peak memory allocated
by PyTorch on the GPU after resetting peak statistics. This includes
the live model and optimizer state. Driver and cached free memory
are outside that count. The two memory columns below therefore
measure different things. Live Python handles can keep extra
temporaries until collection, especially in native builds.

These local runs used CPython 3.14.10, PyTorch 2.15.0, one CPU
thread on a Ryzen 9 5900X and a shared RTX 3080 Ti with CUDA 13.4.
The two hosts used the same model on each device. Workload and
allocator state affect timing and memory.

| Host | Chunk | CPU peak MiB | CPU median ms | CUDA peak MiB | CUDA median ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Bytecode | Dense | 1,504.0 | 1,749.57 | 874.1 | 14.20 |
| Bytecode | 256 | 986.0 | 1,354.36 | 313.8 | 16.44 |
| Bytecode | 64 | 856.4 | 1,175.61 | 169.8 | 19.34 |
| Native | Dense | 2,017.2 | 1,659.10 | 1,386.1 | 14.29 |
| Native | 256 | 1,040.9 | 1,348.38 | 377.8 | 17.04 |
| Native | 64 | 847.4 | 1,041.28 | 185.8 | 20.11 |

The dense loss was 11.2959681 on CPU and 11.2446327 on CUDA.
Each chunked value was within `1e-6` of its dense counterpart.
The small chunks reduced peak memory on both devices. CPU steps
got faster on this workload. On the shared GPU, bytecode times
ranged from 11.06 to 18.21 ms for dense and from 15.12 to
25.37 ms for 64 positions, with extra projection calls and
gradient additions. Try the largest chunk that fits and measure
it on the actual training data.

See [RFC 0233](../../rfcs/0233-chunked-projection-loss.md) for
the gradient calculation and [the tests](../../tests/rotary_loss.py)
for comparisons with dense PyTorch.

## Measure short answers

Set `GOO_ANSWER_TOKENS` to a number from one to the context length
to score just the last part of each row. It defaults to the full
context. Use the binaries and thread settings from
[Run locally](#run-locally). Repeat with `GOO_DEVICE=cuda`.

```sh
export GOO_ANSWER_TOKENS=16
for choice in 0 1; do
  GOO_PROJECT_TARGETS_ONLY="$choice" python3 -I target/profiles/loss.pyc 32768 1024 256
  GOO_PROJECT_TARGETS_ONLY="$choice" target/profiles/loss 32768 1024 256
done
```

Each row starts with 1,009 prompt tokens followed by 16 answer
tokens. Both runs score 32 tokens over a vocabulary of 32,768.
With a chunk size of 256, the default path projects 2,048 states
in eight calls. Selecting the answer predictions projects 32
states in one call. Each call still covers the full vocabulary.
The model, batch and AdamW settings are identical on each device.

| Host | Projected states | CPU peak MiB | CPU median ms | CUDA peak MiB | CUDA median ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Bytecode | 2,048 | 816.7 | 1,511.64 | 171.7 | 14.86 |
| Bytecode | 32 | 729.5 | 161.54 | 87.8 | 7.30 |
| Native | 2,048 | 845.6 | 1,452.09 | 203.7 | 15.36 |
| Native | 32 | 738.6 | 167.30 | 91.8 | 8.58 |

The loss changed by less than `0.000001` from 10.466138 on CPU
and 10.465019 on CUDA. On this small model the output layer is
expensive compared with the two decoder layers. A wider or deeper
decoder, a smaller vocabulary or longer answers can change the
balance.

As a control, set `GOO_ANSWER_TOKENS=1024`. With every label
scored both modes projected all 2,048 states. CUDA peaks rounded
to the same 171.7 MiB on bytecode and 203.7 MiB on native. Timing
varied in both directions. Leave selection disabled when there are
few ignored positions unless your own profile shows a benefit.

## Native Python temporaries

The tables above predate [earlier release of native Python handles](../../docs/native.md#lifetime-of-python-temporaries).
Run the same two-row profile with `GOO_ANSWER_TOKENS=1024` and
`GOO_PROJECT_TARGETS_ONLY=0`. At vocabulary 32,768 and 256
positions per chunk, one FP32 projection occupies 32 MiB.
Releasing the logits once the loss and accuracy computations have
finished makes that memory available for backward.

```sh
export GOO_DEVICE=cuda GOO_PROJECT_TARGETS_ONLY=0 GOO_ANSWER_TOKENS=1024
python3 -I target/profiles/loss.pyc 32768 1024 256
target/profiles/loss 32768 1024 256
```

In a fresh run on the same shared GPU, the loss was 10.581753
on all three builds. The second row below repeats the short-answer
test with `GOO_ANSWER_TOKENS=16` and `GOO_PROJECT_TARGETS_ONLY=1`.
Those three losses were 10.465019.

| Projected states | Earlier native peak MiB | Native peak MiB | Bytecode peak MiB |
| --- | ---: | ---: | ---: |
| 2,048 | 203.7 | 171.7 | 171.7 |
| 32 | 91.8 | 87.8 | 87.8 |

For 2,048 states the five-step medians were 20.42, 16.04 and
18.08 ms respectively. The timings varied between runs. Use the
peak allocation figures to compare retention on this workload.

The [regression test](../../tests/rotary_loss.py) uses weak
references to count projection tensors at the next projection and
at the start of backward. Each projection can finish before the
next one even when the computation graph still has work to do.

## Measure activation checkpointing

Use a small vocabulary to isolate the cost of storing intermediate
activations in a deeper decoder. The optional fourth argument
selects eight layers of width 256 with four heads and feed-forward
width 768. `deep` keeps the ordinary autograd graph and `recompute`
enables [activation checkpointing](../rotary_lm/README.md#recompute-block-activations).
Both use the same data, initialization and training loop.

After the [build above](#run-locally), run each variant in its
own process. Set `GOO_DEVICE=cuda` to repeat the loop on CUDA.

```sh
export GOO_DEVICE=cpu OMP_NUM_THREADS=1 MKL_NUM_THREADS=1 OPENBLAS_NUM_THREADS=1
for mode in deep recompute; do
  python3 -I target/profiles/loss.pyc 256 1024 0 "$mode"
  target/profiles/loss 256 1024 0 "$mode"
done
```

On the same machine and software stack as above, both variants
scored 2,048 targets with loss 5.6898069 on CPU and 5.7102804 on
CUDA. Each timing includes forward, backward and AdamW. CPU
memory is process peak RSS. CUDA memory counts peak allocations
reported by PyTorch after warmup.

| Host | Recompute | CPU peak MiB | CPU median ms | CUDA peak MiB | CUDA median ms |
| --- | --- | ---: | ---: | ---: | ---: |
| Bytecode | Off | 1188.4 | 1903.20 | 417.7 | 29.76 |
| Bytecode | On | 906.8 | 2810.52 | 159.8 | 54.47 |
| Native | Off | 1190.3 | 1927.01 | 430.6 | 36.20 |
| Native | On | 926.0 | 2600.99 | 163.9 | 53.12 |

Here the extra work reduced peak CUDA allocation by about 62%.
Across the five measured steps, GPU times ranged from 26 to 37 ms
with the ordinary graph and 41 to 60 ms with replay. Timing on a
shared device varies. Use the option when saved activations are
a limiting factor and check again at the intended batch size.
For gradient and random-state checks see the [replay tests](../../tests/rotary_replay.py)
and [RFC 0236](../../rfcs/0236-activation-checkpointing.md).
