# Measure attention on padded rows

Compare the [rotary decoder](../rotary_lm/README.md#train-with-compact-attention)
with its default mask and with `compact_attention=True`. Run each
configuration in a fresh process on Linux with PyTorch installed.

```sh
cargo build --release --locked
target/release/goo build workloads/attention_profile -t native -o target/attention
export GOO_DEVICE=cpu GOO_PRECISION=fp32
for size in 64 1024 4096; do
  for layout in right gaps; do
    for mode in dense compact; do
      target/attention "$mode" "$layout" "$size"
    done
  done
done
```

For a CUDA run select an available GPU, set `GOO_DEVICE=cuda`
and repeat the loop. Set `GOO_PRECISION=bf16` for BF16 autocast
with FP32 parameters. Start small. The length is a multiple of
eight from 8 through 8,192 and includes every input column.
Large cases can exhaust memory on some devices.

The [program](src/main.goo) uses seed 42 and the same four
rows in each pair. It keeps all, seven eighths, six eighths and
five eighths of their tokens. The `right` case puts padding at
the end. The `gaps` case pads the beginning of each eight-token
group. Score adjacent real tokens only. Compare loss and target
counts within each pair because the two layouts have different
numbers of scored pairs.

Each pass runs a two-layer model of width 64 with four query
heads, feed-forward width 128 and vocabulary size 256. The timed
interval includes forward, next-token cross-entropy in FP32 and
backward. No optimizer is involved. The program checks gradient
finiteness after warmup and verifies each loss outside the timed
region. It clears gradients to `None` between passes. The median
and range use seven runs after two warmups.

On CPU the peak covers the Linux process lifetime, including
CPython, PyTorch and the allocator. The CUDA peak covers tensor
allocations tracked by PyTorch after warmup, including the model,
inputs and gradients. CUDA synchronization brackets each timed
interval. Compare memory within one device and precision.

## Measurements

One local run used CPython 3.14.10 and PyTorch 2.15.0 on a Ryzen
9 5900X with one CPU thread and a shared RTX 3080 Ti with CUDA 13.4.
The figures are observations on that machine. Timing can vary,
especially for small batches. Memory is the peak in MiB. Time
is the median in milliseconds.

| Device | Padding | Length | Dense MiB | Compact MiB | Dense ms | Compact ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| CPU FP32 | right | 64 | 542.1 | 539.3 | 6.75 | 9.24 |
| CPU FP32 | gaps | 64 | 541.1 | 540.9 | 7.97 | 7.26 |
| CPU FP32 | right | 1024 | 702.1 | 660.1 | 300.87 | 212.14 |
| CPU FP32 | gaps | 1024 | 705.9 | 662.7 | 273.16 | 211.98 |
| CPU FP32 | right | 4096 | 1613.8 | 1040.0 | 4357.14 | 1955.74 |
| CPU FP32 | gaps | 4096 | 1613.5 | 1054.9 | 4204.60 | 2022.52 |
| CUDA BF16 | right | 64 | 35.1 | 35.1 | 7.74 | 8.71 |
| CUDA BF16 | gaps | 64 | 35.1 | 35.1 | 10.07 | 7.45 |
| CUDA BF16 | right | 1024 | 88.7 | 71.0 | 6.80 | 5.32 |
| CUDA BF16 | gaps | 1024 | 88.7 | 72.1 | 7.96 | 9.73 |
| CUDA BF16 | right | 4096 | 496.7 | 192.2 | 24.35 | 10.99 |
| CUDA BF16 | gaps | 4096 | 496.7 | 196.5 | 24.29 | 9.82 |
| CUDA FP32 | right | 4096 | 806.6 | 253.8 | 80.46 | 42.56 |
| CUDA FP32 | gaps | 4096 | 806.6 | 258.1 | 82.55 | 44.06 |

Across those pairs the largest absolute difference in mean loss
was below 0.000001 in FP32 and 0.000014 in BF16. The two 4,096
column layouts scored 13,308 and 11,775 targets respectively.
Short inputs can be slower with the extra checks. The compact
path still runs all four rows at the full input length. Actual
costs depend on PyTorch's attention backend and device.

## Try a long restart

Prepare the [streaming files](../rotary_train/README.md#stream-a-collection-of-files)
and select a GPU that supports BF16. Run the following commands
with both hosts using the same installation.

```sh
export GOO_DEVICE=cuda GOO_PRECISION=bf16 GOO_DETERMINISTIC=1
export CUBLAS_WORKSPACE_CONFIG=:4096:8 GOO_COMPACT_ATTENTION=1
export GOO_EPOCHS=2 GOO_SAMPLER=shuffle GOO_SHUFFLE_BATCHES=4 GOO_CORPUS_FORMAT=shards
export GOO_CONTEXT=4095 GOO_BATCH_SIZE=4 GOO_ACCUMULATE=2
export GOO_SAVE_STATE=target/stream/long.pt
GOO_MAX_UPDATES=1 target/release/goo run workloads/rotary_train -t python -- target/stream/train.json target/stream/held_out.md
GOO_RESUME="$GOO_SAVE_STATE" target/release/goo run workloads/rotary_train -t native -- target/stream/train.json target/stream/held_out.md
```

With the default seed 42 the 19 training rows provided 70,579
targets per epoch. The resumed checkpoint after six updates
matched uninterrupted compact training exactly, including AdamW
and random state. Validation loss fell from 5.757945 to 3.964813
on 4,868 targets. A separate dense run reached 3.964976. The
two modes rounded differently and predicted 820 and 824 targets
correctly. Use the same mode throughout a run.
