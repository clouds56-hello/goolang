# Run a rotary language model experiment in Goo

Give the [training command](src/main.goo) two files. It learns to
predict the next byte of the first and reports its performance on
the second. Goo builds the batches, creates a [decoder](../rotary_lm/README.md)
and AdamW, runs the [epoch loop](../causal_epoch/README.md) and
saves restart points. Both hosts use CPython with PyTorch. You can
run this example without writing a Python driver or installing a wheel.

## Try a restart

From the repository root on Linux, run two epochs in bytecode and
the remaining two in a native executable. The native build also
needs Clang and the matching Python development headers. Set
`GOO_PYTHON` to the interpreter with PyTorch if needed. The file
revisions below keep the input bytes fixed as the docs change.

```sh
cargo build --release --locked
mkdir -p target/rotary
git show f97736c:docs/targets.md > target/rotary/train.md
git show f97736c:docs/macros.md > target/rotary/held_out.md
export CUDA_VISIBLE_DEVICES=""
export GOO_SAVE_STATE=target/rotary/model.pt
GOO_EPOCHS=2 target/release/goo run workloads/rotary_train -t python -- target/rotary/train.md target/rotary/held_out.md
GOO_EPOCHS=4 GOO_RESUME="$GOO_SAVE_STATE" target/release/goo run workloads/rotary_train -t native -- target/rotary/train.md target/rotary/held_out.md
```

Expect five evaluations in total. On one CPU thread with CPython
3.14.10 and PyTorch 2.15.0, seed 42 gave the following output.

```text
epoch 0  loss 5.758929  correct 19/4868
epoch 1  loss 3.216781  correct 846/4868
epoch 2  loss 3.048804  correct 1017/4868
resuming after epoch 2
epoch 3  loss 2.978165  correct 1128/4868
epoch 4  loss 2.878458  correct 1264/4868
```

Loss is mean cross-entropy in nats per target byte. `correct` counts
the targets that had the highest predicted score. Both documents
are short. This exercise checks a training pipeline and restart
behavior. It gives little information about language quality on a
larger corpus.

## Data and settings

The [loader](src/data.goo) reads raw bytes, including newlines and
zeroes, from separate files with at least two bytes each. A window
advances by `GOO_CONTEXT` bytes and includes one extra byte for the
last label. Adjacent windows share one byte. Each byte after the
first is scored exactly once. The loader keeps short rows and partial
batches, pads on the right, and marks real bytes with a Boolean mask.
Only training windows are shuffled. Both converted files and their
row views stay in CPU memory, with zero worker processes.

With these files and defaults the model has 115,008 parameters.
Each training epoch has 449 rows, 57 batches, 28,712 targets and
19 updates. The validation set has 77 rows and 4,868 targets.
Gradients accumulate as sums. Before each update the loop divides
by the actual target count in that group, then clips the norm.

| Environment | Default | Meaning |
| --- | ---: | --- |
| `GOO_EPOCHS` | 4 | Total epochs including any already completed |
| `GOO_SEED` | 42 | Nonnegative seed set before model construction |
| `GOO_CONTEXT` | 64 | Targets per window, from 1 to 8,192 |
| `GOO_BATCH_SIZE` | 8 | Rows per batch |
| `GOO_ACCUMULATE` | 3 | Batches per AdamW step, including a final partial group |
| `GOO_WIDTH`, `GOO_HEADS` | 64, 4 | Width must provide an even number of coordinates per head |
| `GOO_LAYERS`, `GOO_FF_WIDTH` | 2, 128 | Number of blocks and width of each gated feed-forward layer |
| `GOO_LEARNING_RATE` | 0.004 | Positive constant AdamW rate |
| `GOO_MAX_GRAD_NORM` | 1.0 | Set to zero to disable clipping |
| `GOO_DEVICE` | `cpu` | `cpu` or `cuda` for the first visible GPU |
| `GOO_PRECISION` | `fp32` | `bf16` enables autocast during each forward with FP32 weights |
| `GOO_DETERMINISTIC` | 0 | Set to 1 to require [strict algorithms](../../packages/tensors/README.md#scope-deterministic-algorithms) |
| `GOO_SAVE_STATE` | empty | Write a checkpoint after each trained and validated epoch |
| `GOO_RESUME` | empty | Start from a trusted checkpoint |

For a GPU run, allow the desired device in `CUDA_VISIBLE_DEVICES`
before starting the process. Use a fresh checkpoint for the new
device. Strict mode may require `CUBLAS_WORKSPACE_CONFIG=:4096:8`.
Use BF16 only on hardware with suitable support. The CLI sets
PyTorch to one CPU thread. Its reproducibility checks assume the
same device and software stack.

## What a restart keeps

The [checkpoint](src/checkpoint.goo) includes weights, AdamW
moments and step counts, training and validation reports, model
configuration, settings, SHA-256 digests of both files and PyTorch
generator states. CUDA runs include the CUDA generator state, and
strict CUDA runs record the cuBLAS workspace setting. The format
is `goo.rotary_train` version 1. Use trusted files only.

You may move an input file without changing its contents, change
the output path and raise `GOO_EPOCHS`. An earlier target fails.
An equal target performs no training, validation or save. Set both
path variables to continue updating the same file. The command
writes beside the destination and replaces it after serialization.
An interrupted epoch can be replayed from the previous checkpoint.
Save paths must have an existing parent and leave both inputs
untouched, including aliases through links.

With the [decoder wheel](../rotary_lm/README.md#run-a-small-training-job)
installed, you can inspect the trained model in Python.

```python
import torch
import rotary_lm

state = torch.load("target/rotary/model.pt", map_location="cpu", weights_only=True)
model = rotary_lm.make_decoder(**state["settings"]["config"])
model.load_state_dict(state["model"])
model.eval()
print(state["epoch"], state["updates"], state["validation"]["tokens"])
```

To predict more bytes, pass the restored model and a batch of
token IDs to [`rotary_lm.generate`](../rotary_lm/README.md#generate-from-padded-prompts).
Use the model's `max_length` as the limit on prompt width.

## Verify the experiment

```sh
GOO_TEST_NATIVE=1 cargo test --release --locked --test rotary rotary_training_command -- --ignored --nocapture
GOO_DEVICE=cuda GOO_TEST_NATIVE=1 cargo test --release --locked --test rotary rotary_training_command -- --ignored --nocapture
```

The [reference loop](../../tests/rotary_training.py) compares all
16 batches and six updates of a small uneven corpus. It checks
padding, gradients, model and optimizer tensors, reports and random
states, then resumes in both directions. The CPU checks also inject
failed updates and partial writes. FP32 and BF16 passed on one CPU
and an RTX 3080 Ti with strict algorithms.

For seeds 42, 73 and 107 the [Python sample](../../examples/causal_epoch/host.py)
and Goo command printed the same five loss and correct-count pairs
per seed. One native epoch followed by three bytecode epochs
reproduced every saved field after 76 updates of uninterrupted
bytecode training. See [RFC 0222](../../rfcs/0222-rotary-training-command.md).
