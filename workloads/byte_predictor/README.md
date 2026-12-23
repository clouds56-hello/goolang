# Move a PyTorch model and collator into Goo

The [training client](../../examples/causal_epoch/host.py) starts
with a Python `BytePredictor` and a `collate` function. Choose how
much to move. Every row uses the same PyTorch layers, DataLoader,
autograd, AdamW, [epoch loop](../causal_epoch/README.md), data and seed.

| Client option | Constructor | Forward pass | Collator |
| --- | --- | --- | --- |
| No option | Python | Python | Python |
| `--goo-forward` | Python | Goo | Python |
| `--goo` | Goo | Goo | Goo |

## Try the migration

Run the [original client](../causal_epoch/README.md#run-the-client)
first. Keep the same `py` variable, wheel directory and two input
files. For CPython 3.14 bytecode, run

```sh
target/release/goo wheel workloads/byte_predictor --out-dir target/epoch
"$py" -I -m pip install --no-index target/epoch/byte_predictor-0.1.0-cp314-none-any.whl
"$py" -I examples/causal_epoch/host.py target/epoch/train.md target/epoch/held_out.md --goo
```

For the native extension on Linux x86-64, use the native environment
from the same guide and run

```sh
target/release/goo wheel workloads/byte_predictor -t extension --out-dir target/epoch
"$py" -I -m pip install --no-index target/epoch/byte_predictor-0.1.0-cp314-cp314-linux_x86_64.whl
"$py" -I examples/causal_epoch/host.py target/epoch/train.md target/epoch/held_out.md --goo
```

The separate `--rotary` option changes the architecture. It uses
the [rotary decoder](../rotary_lm/README.md).

## Move only the forward pass

After installing either wheel, keep the Python constructor and
collator with this command.

```sh
"$py" -I examples/causal_epoch/host.py target/epoch/train.md target/epoch/held_out.md --goo-forward
```

In the client, a subclass inherits the original initializer and
changes a single method.

```python
import byte_predictor


class Predictor(BytePredictor):
  forward = byte_predictor.forward
```

The [exported method](src/model.goo) receives the actual instance.
Calling `model(**batch)` keeps Python's module hooks, and replacing
`model.output` takes effect on the next call. See
[RFC 0287](../../rfcs/0287-byte-predictor-forward.md#guide) for a
runnable example and the expected inputs.

The [training test](../../tests/byte_predictor.py) compares both
migrations with the Python original. It checks the gradients,
parameters, AdamW state and report after each of three updates in
FP32 and FP64. All three paths produced the same
[five validation reports](../causal_epoch/README.md#run-the-client)
with bytecode and extension wheels on CPU.

## What crosses the boundary

- [`make_model`](src/model.goo) returns a PyTorch `nn.Module`.
  Its child names and initialization order match the Python class.
  You can pass a `state_dict` between the two models.
- Inside `make_model`, Python's `MethodType` binds the receiver to a
  [named Goo callback](../../docs/python.md#call-a-goo-function-by-keyword).
  Each forward pass reads the current children and invokes them as
  modules. A hook that changes the embedding output affects the GRU.
  A copied model uses its own projection.
- Goo callers see a [named view](../../docs/python.md#give-a-python-object-a-named-view)
  called `BytePredictor`. It describes just this model. Goo infers
  `Tensor` for `model.embedding.weight`, `model.embedding(input_ids)`
  and `model.output(hidden)`, and `(Tensor, Tensor)` for
  `model.recurrent(features)`. A hook that returns an invalid result
  fails at that call.
- [`collate`](src/batches.goo) accepts a list of one-dimensional
  CPU tensors. PyTorch pads the rows on the right. A local `#[pyi]`
  signature types the size queries. The mask comes from row lengths
  so a zero inside the input stays a real training token.

The sample resets the recurrent state for each window. It uses the
DataLoader in the calling process. The comparison covers CPU
training and transfer of parameters via state dictionaries.

## Call the model from another Goo package

Add a local dependency named `predictor` pointing to this directory.
The [runnable example](../../rfcs/0267-byte-predictor-view.md#guide)
shows the manifest and a complete program.

```rust
use predictor::batches::collate;
use predictor::model::make_model;
use python::torch::Tensor;

fn predict(rows: [Tensor]) -> (Tensor, Tensor) {
  let model = make_model();
  let batch = collate(rows);
  let logits = model(**batch)["logits"];
  (model.embedding.weight, logits)
}
```

Use `model(**batch)` to run PyTorch's module hooks. Calling
`model.forward(**batch)` directly skips the outer hooks. Both paths
invoke the current child modules. Replacing the projection with an
`nn.Sequential` containing that projection still works. Reading
`model.output.weight` afterward raises `AttributeError` because the
container has no weight of its own.

## Consume a PyTorch DataLoader

A separate Goo client can accept the loader your Python code
already uses. The [iterator signature](../../docs/python.md#keep-python-iterator-items-typed)
describes one kind of loader. The [item signature](../../docs/python.md#read-python-items-by-key)
applies to its tensor dictionary. Python keeps the original
dictionary and the sampler still selects the rows.

Use the [client manifest](../../rfcs/0267-byte-predictor-view.md#guide)
in a directory next to `workloads/`. Save this as `src/main.goo`.

```rust
use predictor::batches::collate;
use predictor::model::{BytePredictor, make_model};
use python::builtins::dict as BatchDict;
use python::collections::abc::Iterator;
use python::torch::Tensor;
use python::torch::utils::data::DataLoader;

#[pyi]
type Batches: DataLoader {
  #[protocol(iter)]
  fn batches(self) -> Iterator<Batch>;
}

#[pyi]
type Batch: BatchDict {
  #[protocol(getitem)]
  fn field(self, _: str) -> Tensor;
}

pub fn make_predictor() -> BytePredictor {
  make_model()
}

pub fn prepare(rows: [Tensor]) -> dict<str, Tensor> {
  collate(rows)
}

type OnBatch = (Tensor, Tensor, Tensor) => bool;

pub fn visit(model: BytePredictor, loader: Batches, on_batch: OnBatch) -> int {
  let mut count = 0n;
  for batch in loader {
    let ids = batch["input_ids"];
    let mask = batch["attention_mask"];
    let logits = model(**batch)["logits"];
    count += 1n;
    if !on_batch(ids, mask, logits) { break; }
  }
  count
}
```

From that client directory run `goo build . -t python -o client.pyc`.
For a native extension use `goo build . -t extension -o client.so`.
Keep just one build in the import directory. Run this Python script
from the same directory with PyTorch installed.

```python
import torch
from torch.utils.data import DataLoader
import client

rows = [torch.tensor(x) for x in [[0, 7, 4], [8, 9], [1, 0]]]
loader = DataLoader(rows, batch_size=2, collate_fn=client.prepare)
model = client.make_predictor()


def receive(ids, mask, logits):
  print(tuple(logits.shape), int(mask.sum()))
  return True


visited = client.visit(model, loader, receive)
assert visited == 2
```

```text
(2, 3, 256) 5
(1, 2, 256) 2
```

The first batch contains five bytes and one padding position.
The zero in the first row counts as a real byte. The final batch
contains just one row. `receive` can return `False` to stop after
the current batch. Goo makes no further request. A loader using
workers may have prefetched more rows. The [callback parameter](../../docs/python.md#accept-a-python-callback)
checks callability before creating the iterator. Each call must
return a Python `bool`.

This view fits the two tensor fields returned by `prepare`.
`model(**batch)` forwards every key to PyTorch. If the loader adds
metadata, pass only the arguments the model accepts. The [client
test](../../tests/fixtures/predictor_batches.py) checks the original
tensors, mask positions, hook output and gradients. A [second
test](../../tests/fixtures/predictor_workers.py) lets two spawned
workers import the compiled collator.

## Read mixed batches with TypedDict

Keep `src/main.goo` from the [DataLoader example](#consume-a-pytorch-dataloader).
A training batch also carries labels and a file name. A prediction
batch can omit the labels. If the Python project already has this
type, import it. For this example put `batches.py` beside `Goo.toml`.

```python
from typing import NotRequired, TypedDict

from torch import Tensor


class Batch(TypedDict):
  input_ids: Tensor
  attention_mask: Tensor
  source: str
  labels: NotRequired[Tensor]
```

Include the client directory and the [installed PyTorch sources](../../docs/python.md#use-an-installed-library)
in the client's `type_paths` so the compiler can find `Batch` and
`Tensor`. For example, with a local CPython 3.14 environment, add
this section to `Goo.toml`.

```toml
[python]
type_paths = [".", ".venv/lib/python3.14/site-packages"]
```

Add `src/mixed.goo`. An [iterable](../../docs/python.md#accept-a-python-iterable)
gives the type of one batch. The same function accepts a DataLoader,
a Python list of prepared batches or a generator.
The [Python declaration](../../docs/python.md#read-a-python-typeddict)
supplies the type for each literal key. Select the two model inputs
by name to keep the other fields out of the call.

```rust
use predictor::model::BytePredictor;
use python::batches::Batch as MixedBatch;
use python::collections::abc::Iterable;
use python::torch::Tensor;

type Report = (str, Tensor | None, Tensor) => bool;

pub fn visit_mixed(model: BytePredictor, loader: Iterable<MixedBatch>, report: Report) -> int {
  let mut count = 0n;
  for batch in loader {
    let source = batch["source"];
    let labels: Tensor | None = if "labels" in batch { batch["labels"] } else { None };
    let logits = model(
      input_ids: batch["input_ids"],
      attention_mask: batch["attention_mask"]
    )["logits"];
    count += 1n;
    if !report(source, labels, logits) { break; }
  }
  count
}
```

Rebuild the client. Run this script beside `batches.py`. Each
minibatch here comes from a single file. An attention mask marks
padding so real zero bytes keep their labels. `client.prepare` returns
a [tensor-only dictionary](../../docs/python.md#share-a-goo-dictionary-with-python).
Build a mixed record with the same tensors and a string field for
the source file.

```python
import torch
from torch.utils.data import DataLoader
import client

rows = [("train.txt", [0, 7, 4]), ("train.txt", [8, 9]), ("predict.txt", [1, 0])]


def prepare(group):
  source = group[0][0]
  tensors = client.prepare([torch.tensor(row) for _, row in group])
  batch = {**tensors, "source": source}
  if source == "train.txt":
    batch["labels"] = batch["input_ids"].masked_fill(~batch["attention_mask"], -100)
  return batch


def report(source, labels, logits):
  print(source, labels is not None, tuple(logits.shape))
  return True


loader = DataLoader(rows, batch_size=2, collate_fn=prepare)
assert client.visit_mixed(client.make_predictor(), loader, report=report) == 2
```

```text
train.txt True (2, 3, 256)
predict.txt False (1, 2, 256)
```

An absent `"labels"` key takes the `else` branch. A present label
must be a tensor. If the producer also uses `None` for a missing
label, replace that line with `let labels = batch.get("labels");`.
Goo [infers the optional result](../../docs/python.md#supply-a-default-with-get)
and Python handles the lookup.

To pause after one batch, pass a generator such as
`stream = (batch for batch in loader)` and return `False` from
`report`. The next call with `stream` resumes at the second batch.
Passing the DataLoader itself starts another pass. To inspect
one batch in Goo, use `let cursor = py::iter(loader);` and
`let batch = py::next(cursor, None);` with `python::builtins`
imported as `py`. [The first result](../../docs/python.md#read-one-item-with-iter-and-next)
has type `MixedBatch | None`. Check for `None` before reading a
field, then pass `cursor` to `visit_mixed` for the remaining batches.
The [mixed batch test](../../tests/fixtures/predictor_mixed.py)
compares hook order, tensor identity, logits, gradients and updated
weights against Python for uninterrupted and resumed passes.

If you [build a wheel](../../docs/python.md#install-a-compiled-module),
give `[package]` a version such as `version = "0.1.0"` and add
`requires = ["torch"]` under `[python]`. Keep `batches.py` in the
calling Python project. The direct import of `Batch` needs that
module at runtime. The Goo wheel contains the compiled client,
and its type search paths stay on the build machine.

## Verify the result

With one CPU thread, PyTorch 2.15.0 and seed 42, both builds matched
[all five validation lines](../causal_epoch/README.md#run-the-client).
The last mean loss was `3.114082` with 1,048 of 4,868 targets correct.

The [comparison test](../../tests/byte_predictor.py) uses the original
Python class and collator as the reference. It checks right padding,
hook results, child replacement, logits and three AdamW updates,
including a partial accumulation group. It compares gradients,
weights, optimizer state and validation reports with zero tolerance
in FP32 and FP64. It also runs the original command with the Goo
predictor unavailable, then verifies `--goo` uses both Goo functions
and prints the same five reports on a small test corpus.

```sh
GOO_TEST_NATIVE=1 cargo test --locked --release --test python causal_epoch_client -- --ignored --nocapture
cargo test --locked --release --test cli wheels::install_training_modules -- --ignored --nocapture
cargo test --locked --release --test cli python_types::predictor -- --include-ignored --nocapture
```

The first command tests the compiled modules. The second installs the
wheels in fresh environments. The third tests the [Goo caller](../../tests/cli/python_predictor.rs)
with and without PyTorch type information. It also runs the worker
test, which needs local sockets for sharing CPU tensors. See [RFC 0264](../../rfcs/0264-byte-predictor-migration.md)
for a minimal DataLoader call.
