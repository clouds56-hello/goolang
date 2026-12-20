# Move a PyTorch model and collator into Goo

The [training client](../../examples/causal_epoch/host.py) has a
Python `BytePredictor` and a `collate` function. Use `--goo` to
swap in their Goo equivalents. PyTorch still supplies the embedding,
GRU, linear layer, DataLoader, autograd and AdamW. Both paths use the
same [epoch loop](../causal_epoch/README.md), data and seed.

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

Omit `--goo` to run the original Python model. The separate
`--rotary` option changes the architecture. It uses the
[rotary decoder](../rotary_lm/README.md).

## What crosses the boundary

- [`make_model`](src/model.goo) returns a PyTorch `nn.Module`.
  Its child names and initialization order match the Python class.
  You can pass a `state_dict` between the two models.
- Python's `MethodType` binds the receiver to a
  [named Goo callback](../../docs/python.md#call-a-goo-function-by-keyword).
  Each forward pass reads the current children and invokes them as
  modules. A hook that changes the embedding output affects the GRU.
  A copied model uses its own projection.
- The registered children are dynamic attributes on `nn.Module`.
  [Inline checks](../../rfcs/0255-postfix-type-ascription.md) keep
  their results typed. The GRU returns a pair of tensors. The
  projection's result goes into the `logits` entry expected by the
  existing client.
- [`collate`](src/batches.goo) accepts a list of one-dimensional
  CPU tensors. PyTorch pads the rows on the right. A local `#[pyi]`
  signature types the size queries. The mask comes from row lengths
  so a zero inside the input stays a real training token.

The sample resets the recurrent state for each window. It uses the
DataLoader in the calling process. The comparison covers CPU
training and transfer of parameters via state dictionaries.

## Verify the result

With one CPU thread, PyTorch 2.15.0 and seed 42, both builds matched
[all five validation lines](../causal_epoch/README.md#run-the-client).
The last mean loss was `3.114082` with 1,048 of 4,868 targets correct.

The [comparison test](../../tests/byte_predictor.py) uses the original
Python class and collator as the reference. It checks right padding,
hooks, child replacement, logits and three AdamW updates, including a
partial accumulation group. It compares gradients, weights, optimizer
state and validation reports with zero tolerance in FP32 and FP64.

```sh
GOO_TEST_NATIVE=1 cargo test --locked --release --test python causal_epoch_client -- --ignored --nocapture
cargo test --locked --release --test cli wheels::install_training_modules -- --ignored --nocapture
```

The first command tests the compiled modules. The second installs the
wheels in fresh environments. See [RFC 0264](../../rfcs/0264-byte-predictor-migration.md)
for a minimal DataLoader call.
