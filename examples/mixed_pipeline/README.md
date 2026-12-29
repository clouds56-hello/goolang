# A classifier with four backends in one file

[The program](src/main.goo) scores text using a small lookup table.
The two columns in the example favor ASCII bytes and bytes with the
high bit set. A prediction of `-1` means neither class was confident
enough. The table is a deterministic fixture, so you can check the
whole path without downloading a model.

| Function | Runs on | Work |
| --- | --- | --- |
| `predict` | CPython | Look up token rows in a PyTorch tensor and average their probabilities |
| `tokenize` | Native CPU | Encode UTF-8 and return the byte IDs |
| `probabilities` | TileLang | Compute a numerically stable softmax for each row |
| `classify` | WebAssembly | Select the highest score above the threshold |

PyTorch keeps the table and intermediate tensors on the selected device.
The call to `.tolist()` synchronizes with that device. Only the vector
of class scores crosses into Wasm. This small example illustrates the
data transfers. Each call and copy has a cost.

## Run it

Use Linux, Clang, matching CPython development headers and
the [TileLang environment](../../docs/tilelang.md#try-it). From the
repository root, run these commands with the default Python host.

```sh
goo check examples/mixed_pipeline
goo test examples/mixed_pipeline
GOO_DEVICE=cpu goo run examples/mixed_pipeline
goo tile examples/mixed_pipeline --kernel probabilities
```

The CPU run prints `Native tokenization, TileLang probabilities and Wasm classification matched on cpu`.
On a CUDA machine, use `GOO_DEVICE=cuda`. For a virtual environment,
set `GOO_PYTHON` to its interpreter and `GOO_PYTHON_CONFIG` to the
matching `python3-config`. Use `--python-version` for 3.12 or 3.13.

## Call it from Python

```sh
goo build examples/mixed_pipeline
goo wheel examples/mixed_pipeline
```

Install the wheel or add `examples/mixed_pipeline/build` to the module
search path. Keep the emitted libraries alongside the bytecode. If your
compiler omits `.wasm.so`, [install the Wasm host](../../docs/python.md#distribute-python-and-wasm).

```python
import torch
import mixed_pipeline as model

table = torch.randn(256, 7)
text = "Goo茶"
ids = list(text.encode())
expected = table[ids].softmax(-1).mean(0).argmax().item()
assert model.predict(text, table, 0.0) == expected
```

The [function target guide](../../docs/targets.md#choose-a-backend-for-one-function)
covers data types, helper calls and packaging.
