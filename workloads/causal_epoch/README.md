# Train a Python model with a Goo loop

Keep your PyTorch model, data loader and optimizer. Replace the
training and validation loops with functions from a compiled
[package](Goo.toml). The [Python sample](../../examples/causal_epoch/host.py)
trains a byte-level recurrent model. The same interface accepts other
models that return a vocabulary score at each input position.

## Run the client

Use an environment with PyTorch already installed. These commands
use CPython 3.14 on Linux x86-64. For other Python versions pass
`--python-version` to `goo wheel` and install the generated filename.

```sh
cargo build --release --locked
export CUDA_VISIBLE_DEVICES=""
mkdir -p target/epoch
target/release/goo wheel workloads/causal_epoch --out-dir target/epoch
python3 -m venv --system-site-packages target/epoch/env
py=target/epoch/env/bin/python
"$py" -I -m pip install --no-index target/epoch/causal_epoch-0.1.0-cp314-none-any.whl
git show f97736c:docs/targets.md > target/epoch/train.md
git show f97736c:docs/macros.md > target/epoch/held_out.md
"$py" -I examples/causal_epoch/host.py target/epoch/train.md target/epoch/held_out.md
```

To try the [native extension](../../docs/python.md#compile-a-python-extension)
with the same client, install that build into its own environment.
This build needs Clang and matching CPython development headers.

```sh
target/release/goo wheel workloads/causal_epoch -t extension --out-dir target/epoch
python3 -m venv --system-site-packages target/epoch/native
py=target/epoch/native/bin/python
"$py" -I -m pip install --no-index target/epoch/causal_epoch-0.1.0-cp314-cp314-linux_x86_64.whl
"$py" -I examples/causal_epoch/host.py target/epoch/train.md target/epoch/held_out.md
```

Both builds gave the following validation results with PyTorch 2.15.0,
seed 42 and one CPU thread. The model starts with random weights.
It sees 28,712 next-byte targets each epoch. The validation document
has 4,868 targets. Each row has up to 65 bytes and overlaps the next
row by one byte. Right padding never adds a target.

| Epoch | Mean held-out loss | Correct next bytes |
| ---: | ---: | ---: |
| 0 | 5.557514 | 7 |
| 1 | 3.494435 | 706 |
| 2 | 3.297129 | 917 |
| 3 | 3.186482 | 949 |
| 4 | 3.114082 | 1,048 |

This is a small migration example. It loads two documents into
memory and resets recurrent state at row boundaries. For large
corpora pass a streaming iterable, or use the
[standalone transformer](../byte_lm/README.md#stream-a-text-file).

## Move the model too

To keep the same architecture, install the
[Goo byte predictor](../byte_predictor/README.md) alongside this
package. Pass [`--goo-forward`](../byte_predictor/README.md#move-only-the-forward-pass)
to move only `BytePredictor.forward`. Pass `--goo` to also move
construction and `collate`. With neither option, the sample still
uses the original Python model and collator.

To try a different architecture, install the
[Goo decoder](../rotary_lm/README.md) alongside the epoch
loop and pass `--rotary` to the same sample. The data loader, AdamW
setup and training loop stay the same. A
[named callback](../../docs/python.md#call-a-goo-function-by-keyword)
receives the model inputs as Python keywords.

## Replace an epoch

For an existing model, keep the objects and move one epoch at a
time. Run this code inside your Python training program.

```python
import causal_epoch as loop

updates = []
train = loop.train_epoch(model, optimizer, train_loader, accumulate=3,
  max_grad_norm=1.0, scheduler=scheduler, on_update=updates.append)
valid = loop.evaluate(model, validation_loader)
print(train["updates"], valid["loss"], valid["accuracy"])
```

In [the Goo implementation](src/training.goo), `model`, `optimizer`
and `batches` use [unannotated parameters](../../docs/python.md#start-without-annotations).
Goo keeps the Python objects, including a custom data loader's iterator
and the optimizer's own state. Optional hooks can default to `None`.
The loop still checks `accumulate: int` and `max_grad_norm: float`,
validates the callback before training and returns a
[typed epoch report](#read-epoch-reports-in-goo).

Training expects the root model in training mode with gradients
enabled. Set any frozen submodules to evaluation mode yourself.
The caller chooses devices, precision, data order and checkpoint
format. For mixed precision, put autocast around each model forward
so cached parameter casts expire before the next update.
The loop uses the supplied optimizer and scheduler state. Use dense
gradients and an optimizer that needs no closure. A [custom optimizer](../../rfcs/0283-optimizer-parameter-identity.md#guide)
can supply `param_groups`, `zero_grad(set_to_none=True)` and `step()`
without type annotations or a PyTorch base class.

Each group supplies an iterable at `group["params"]`. Use the original
model tensors. Two tensors can share storage and still be different
objects. Include every trainable parameter exactly once. Frozen weights
are optional. A duplicate, a foreign object or a missing trainable
parameter raises `ValueError`. Returning a non-tensor from
`model.parameters()` raises `TypeError`. These checks run before
the first batch or optimizer reset.

The [batch reader](src/batch.goo) takes a Python mapping on each
iteration. It copies the mapping, removes `labels` and calls
`model(**inputs)`. Other arguments, including `attention_mask`
and any model-specific fields, keep their original Python values.
Make sure the model accepts every remaining keyword.

| Field | Shape | Rule |
| --- | --- | --- |
| `input_ids` | `[rows, time]` | Nonnegative int64 IDs, at least one row and two time positions |
| `labels` | Same as IDs | Optional unshifted int64 targets, defaulting to the IDs. Use `-100` to ignore a target |
| `attention_mask` | Same as IDs | Optional boolean, int32 or int64 with zero for padding and one for a real token |
| Output | `[rows, time, vocabulary]` | A floating point tensor, a `logits` attribute or a mapping with key `"logits"` |

Use dense tensors on one device. The prediction at index `i` is
scored against the label at `i + 1`. Both positions must be present
in the attention mask. For supervised fine-tuning, set prompt labels
to `-100` while keeping those tokens visible in the mask. This lets
the last prompt position predict the first completion token.

Goo computes cross-entropy from the returned logits. It promotes
FP16 and BF16 scores to FP32 and keeps FP64 scores in FP64. A model's
own loss, auxiliary objectives and custom shifting rules are outside
this interface. Do not supply pre-shifted labels.

## Score token positions in chunks

For a large vocabulary, pass `loss_chunk_size` to both calls.

```python
train = loop.train_epoch(model, optimizer, train_loader, loss_chunk_size=128)
valid = loop.evaluate(model, validation_loader, loss_chunk_size=128)
```

Leave the size at zero to keep the full forward call. A positive
size uses two methods, supplied by the [rotary decoder](../rotary_lm/README.md#project-hidden-states).

- `model.forward_hidden(**inputs)` returns dense floating hidden
  states with shape `[rows, time, width]`. It runs once per batch.
- `model.project(states)` maps a matrix of up to `loss_chunk_size`
  positions to a matrix of scores with one column per vocabulary
  entry. Keep both outputs on the input device. Use an independent,
  deterministic projection for each position. An existing model
  can expose its linear output layer through this method.
- Use mixed precision around each call as needed. The top-level
  `model(...)` hooks are skipped. Hooks on the projection and its
  gradients may run once per chunk. Distributed wrappers and heads
  with dropout, batch statistics or auxiliary losses need their
  own training integration.
- Keep `on_batch` unset in this mode. The validation observer
  requires full shifted scores. Training still calls `on_update`
  once per completed optimizer step.

The [chunk loop](src/chunked.goo) shifts once, flattens the
positions in row order and computes full-vocabulary loss for
each slice. By default ignored positions still occupy slots. Only scored
targets contribute to the denominator. During training each slice
gets a separate backward through the head. The collected hidden
gradients then flow through the decoder in one backward pass.
This works with frozen layers and shared embedding weights.
Peak score storage scales with the chosen size. Model weights,
optimizer state and hidden activations still need memory.

Different chunk sizes can change rounding. See the
[measurements](../loss_profile/README.md) and
[worked example](../../rfcs/0233-chunked-projection-loss.md#guide).

### Skip ignored positions

For long prompts with short answers, add `project_targets_only=True`
and use a positive chunk size. Apply the same options to validation.

```python
options = dict(loss_chunk_size=128, project_targets_only=True)
train = loop.train_epoch(model, optimizer, train_loader, **options)
valid = loop.evaluate(model, validation_loader, **options)
```

The decoder still processes all input positions. After masking and
shifting, the loop gathers only states that predict a label other
than `-100`. The last prompt state predicts the first answer ID.
Gradients can still reach earlier prompt tokens through attention.
With two rows of 1,009 prompt and 16 answer tokens, the output
layer now projects 32 states in one call. Projection hooks see just
these states, in row order. A batch with no scored positions runs
the hidden forward and contributes its row and batch counts without
running the projection or backward.

A whole optimizer group or evaluation with zero targets still
fails. All workers in `train_parallel_epoch` must choose the same
setting. The target check applies to the global group, even if a
worker contributes zero targets. In Goo, `Progress.advance` accepts
`project_targets_only: true`.

Use the [profile](../loss_profile/README.md#measure-short-answers)
to compare the extra indexing cost with the savings for your data.
[The example](../../rfcs/0252-project-scored-positions.md#guide)
uses two answer lengths.

## Score held-out completions

Use `score_completions` when comparing candidate answers. It reads
the same unshifted batches as training, always selects the scored
positions and never updates the model. Your model must implement
`forward_hidden` and `project` as described [above](#score-token-positions-in-chunks).

```python
rows = []
summary = loop.score_completions(model, validation_loader, on_batch=rows.extend, loss_chunk_size=128)
print(summary["correct_rows"], summary["rows"], summary["loss"])
```

The optional callback receives one list per batch. Use `rows.extend`
for a small dataset or process the list as it arrives. The positive
chunk size defaults to 128. Each row must have at least one scored
token after shifting and masking. The first token of an answer
needs a preceding prompt position.

| Row field | Meaning |
| --- | --- |
| `row` | One-based position in the traversal, including earlier batches |
| `tokens` | Number of scored labels |
| `correct_tokens` | Labels equal to the highest-scoring ID, choosing the lowest ID on ties |
| `exact` | True if all scored labels matched |
| `log_probability` | Sum of the natural log probabilities of the supplied labels |
| `loss` | Negative log probability divided by `tokens` |

The summary returns `batches`, `rows`, `tokens`, `correct_tokens`,
`correct_rows` and token-weighted `loss`. Each prediction uses
the actual preceding tokens, even following a wrong prediction.
An exact answer covers just the supplied labels. Include a stop
token when its prediction matters.

The loop uses evaluation mode, disables gradients, and restores
submodule modes and the PyTorch CPU and initialized CUDA random
states after execution. It leaves existing parameter gradients
alone. A callback error stops scoring. Earlier callback effects
are visible to the caller.

See the [complete example](../../rfcs/0253-score-completions.md#guide)
and [reference tests](../../tests/rotary_scoring.py). For JSON Lines
files use the [rotary command](../rotary_train/README.md#score-held-out-completions).

## Preserve progress in Goo

A Goo caller can use `causal_epoch::training::Progress::start()`
and pass each new stream to `progress.advance`. The progress value
holds the number of completed steps and the original sums for the
epoch. Its `report()` produces the same means as `train_epoch`.
The optional `until` counts updates from the start of this epoch.
Zero consumes the iterable to exhaustion. The `after_step` callback
receives the new progress after gradients are cleared. It is separate
from the Python `on_update` callback, which can inspect the gradients
before cleanup. Resume at a complete optimizer step and give
`advance` the remaining batches. The [rotary command](../rotary_train/README.md#stop-at-an-optimizer-update)
also saves the model, optimizer, sampler position and random states.

## Read epoch reports in Goo

`train_epoch`, `train_parallel_epoch`, `evaluate` and `Progress.report()`
return an [`EpochReport`](src/metrics.goo) on success. Import
`causal_epoch::metrics::EpochReport` to name it in another package.
Goo can also infer the type from a call such as
`let report = evaluate(model, batches)!;`.

| Read | Goo type | Meaning |
| --- | --- | --- |
| `report["batches"]`, `report["rows"]` | `int` | Batches and rows consumed |
| `report["tokens"]`, `report["correct"]` | `int` | Scored targets and correct predictions |
| `report["loss"]`, `report["accuracy"]` | `float` | Mean cross-entropy and fraction correct over scored targets |
| `report["updates"]` | `int` | Optimizer steps, zero for validation |

The [view](../../docs/python.md#declare-python-keys-in-goo) keeps
the Python dictionary live. Reading `report["tokens"]` returns the
current integer. If Python deletes the key or replaces it with a
string, the next read raises `KeyError` or `TypeError` respectively.
`report.get("tokens")` returns `int | None`.

If a Goo wrapper returned `progress.report()` directly as
`Result<PyObject, str>`, change its return type to
`Result<EpochReport, str>`. To keep a dynamic wrapper, widen the
successful value with `let report: PyObject = progress.report()!;`
and return `Result::Ok(report)`. Python callers need no changes.

The [runnable client](../../rfcs/0282-causal-epoch-reports.md#guide)
evaluates the byte predictor. The [rotary command](../rotary_train/src/experiment.goo)
checks the number of validation targets and prints the loss and
correct count directly.

## Keep tensors typed inside the loop

Keep the model, optimizer, data loader and callbacks in Python.
The Goo loop accepts those objects through the same Python API.
It validates the returned batch and model values before using
them as tensors. A [`torch.Tensor` reference](../../docs/python.md#use-an-imported-class)
retains the original device storage and autograd history.

- [Batch validation](src/batch.goo) checks input shapes, label
  types, devices and valid token IDs. The shifted targets and the
  tensor returned by cross-entropy then have type `Tensor`.
- [Chunked projection](src/chunked.goo) keeps its features,
  targets, optional gradient buffer and accumulators typed. The
  [completion scorer](src/scoring.goo) uses the same projected
  tensors. The [distributed reductions](src/collectives.goo)
  accept tensor arguments for counts, losses and worker signatures.
- The [optimizer](src/optimizer.goo) indexes checked model tensors by
  identity during setup. As it visits the groups, it removes each
  selected tensor from this private dictionary and appends it to the
  ordered `Iterable<ModelParameter>`. The caller's lists and mappings
  stay intact. The [parameter view](../../rfcs/0276-causal-epoch-parameters.md)
  gives `p.grad` type `Tensor | None`. Read it again after a backward
  pass or reset. A globally unused weight keeps `None` so AdamW
  skips it even with weight decay.
- The [worker plan](src/parallel_plan.goo) keeps model order for
  broadcasting weights and optimizer group order for gradient
  reductions. Setup checks both parameter sources before a worker
  starts reading data. An [interrupted setup](../../tests/parallel_epoch_errors.py)
  leaves the other worker's weights and input cursor untouched.

The package builds without a local PyTorch installation when emitting
bytecode. The result needs PyTorch when imported. To use installed
annotations while checking, add [`type_paths`](../../docs/python.md#use-an-installed-library)
to the existing `[python]` table. Keep the `requires` entry for the
wheel. The same reference clients run with either configuration.

## Updates and validation

Pass a function or bound method, or omit the argument or pass `None`
to disable reporting. Goo calls the reporter positionally and ignores
its result. Returning `False` lets the loop continue. The
[runnable update example](../../rfcs/0280-causal-epoch-reporters.md#guide)
shows when to inspect a parameter's gradient.

| Entry point | Python call | Checked Goo function type |
| --- | --- | --- |
| `train_epoch` and `train_parallel_epoch` | `on_update(report)` | `(EpochReport) => ()` |
| `evaluate` | `on_batch(scores, targets)` | `(Tensor, Tensor) => ()` |
| `score_completions` | `on_batch(records)` | `(py::list) => ()` |

Here `py` names Python's `builtins`. The dictionary and list are
the original Python objects. A non-callable reporter raises
`ValueError` before the first batch. Each operation checks the
function during setup so a bad reporter on one worker reaches the
[coordinated error check](src/collectives.goo) on every worker.

- The [training loop](src/training.goo) accepts one-shot iterators.
  `accumulate` counts batches per update and defaults to one. It
  runs backward per batch on the sum of scored losses. A short
  final group still updates. An entirely ignored group fails
  before its step.
- The [optimizer code](src/optimizer.goo) divides gradients by the
  group's total scored tokens and checks that their norm is finite.
  A positive `max_grad_norm` clips this global norm. Zero disables
  clipping. After the optimizer step, Goo calls `scheduler.step()`
  and then `on_update(report)` if supplied. The callback can inspect
  the normalized gradients or perform validation.
- Training and validation return a fresh [epoch report](#read-epoch-reports-in-goo)
  with statistics over all scored tokens in the call. Each update
  callback receives a separate dictionary for its own group and
  the one-based update number.
- [Validation](src/evaluation.goo) runs under `torch.no_grad()`
  and restores every module's training flag, including on failure.
  An optional `on_batch(scores, targets)` receives detached, shifted
  scores and labels with ignored positions set to `-100`. Treat
  these views as read-only. If a custom `detach()` returns a
  non-tensor, validation raises `TypeError` before calling the
  reporter. Validation preserves existing gradients.
- The training loop clears gradients on entry, after each update
  and on an interrupted group. Python exceptions propagate to the
  caller. Earlier updates and any callback side effects remain.
  In particular, a scheduler or callback failure happens after the
  optimizer has stepped. Empty streams and validation without
  scored labels raise `ValueError`.
- `train_epoch` and `evaluate` run locally, even inside a process
  group. Reading Python metrics can synchronize the device each
  batch. The caller owns loss scaling and data-loader state.

## Train on uneven worker inputs

Call `train_parallel_epoch` from every member of an initialized
CPU Gloo group. Give each process a plain model, its optimizer and
a different part of the dataset. Use the [two-worker example](../../rfcs/0240-parallel-causal-epoch.md#guide)
to try a short run with `torchrun`. Replace just the epoch call in
an existing distributed client.

```python
summary = loop.train_parallel_epoch(model, optimizer, local_batches,
  accumulate=2, max_grad_norm=1.0, scheduler=scheduler)
if dist.get_rank() == 0:
  print(summary["tokens"], summary["loss"])
```

Each worker takes up to two batches per update in this example.
The [parallel loop](src/parallel.goo) sums the gradients and then
divides by the number of scored targets across the group. A worker
with one target and another with nine contribute a tenth and
nine tenths of the total, respectively. If a worker runs out of
input, it continues to receive updates without reading more data.
One worker can even have an empty loader. A group of batches with
zero scored targets on all workers raises `ValueError`.

- Initialize the default group with `dist.init_process_group("gloo")`
  and destroy it after training. Choose a timeout appropriate for
  the slowest worker. Call the function on every rank with valid
  arguments. Keep loader, backward and callback code free of other
  collectives. PyTorch [all-reduce](https://docs.pytorch.org/docs/stable/distributed#torch.distributed.all_reduce)
  runs inside the loop. Pass the unwrapped module.
- Use contiguous FP32 or FP64 CPU parameters and CPU batches.
  Place CPU autocast inside each model call if needed. Use matching
  model definitions, trainable flags, optimizer groups and step
  settings. Every call checks the layout, then copies rank zero's
  parameters to its peers. The caller must also load equivalent
  optimizer state, scheduler, buffers and other model state on
  every rank. Avoid layers with independently changing buffers.
- Local backward hooks see local contributions. Every worker
  clips the same global gradients and steps its own optimizer and
  scheduler. Globally unused parameters retain `grad=None`.
  `on_update` runs on every worker. Reports count batches and rows
  across workers and each synchronized update once.
- If a local batch, optimizer or hook raises, the failing worker
  gets the original exception. Peers receive a failure before
  moving on. Pending gradients are cleared. After a failed update
  restore a common checkpoint, since an optimizer may already
  have stepped. Use the launcher to handle process exits, missing
  participants or lost connections.

Run the [comparison](../../tests/parallel_epoch.py) with PyTorch
and local loopback sockets. On Linux the native flag runs one
bytecode worker and one extension worker in the same group.

```sh
GOO_TEST_NATIVE=1 cargo test --release --locked --test python causal_epoch_data_parallel -- --ignored --nocapture
```

In the two-worker check, the groups contained 9, 23 and 12 scored
targets. The [Python reference](../../tests/rotary_reference.py)
evaluated unpadded rows and differentiated each global mean on one
process. The check compared every gradient, AdamW moment, weight,
scheduler step and report. It also covered chunked output, tied
weights, an empty worker and [interrupted updates](../../tests/parallel_epoch_errors.py).

## Verify a migration

The [same client](../../tests/causal_epoch.py) runs a separate Python
loop and Goo using a GRU, two optimizer groups, a step scheduler,
immutable batches, mixed training modes and nested validation.
With a matching interpreter and PyTorch installed, run

```sh
GOO_TEST_NATIVE=1 cargo test --locked --release --test python causal_epoch_client -- --ignored --nocapture
cargo test --locked --release --test cli wheels::install_training_modules -- --ignored --nocapture
```

On CPU, every gradient, weight, optimizer moment, scheduler state,
validation score and label matched for nine updates each in FP32
and FP64. The [failure tests](../../tests/causal_epoch_errors.py)
interrupt loading, evaluation, forward, backward, optimizer and
callbacks. See [RFC 0218](../../rfcs/0218-python-training-epoch.md).
