# RFC 0267 · Expose the byte predictor to Goo callers

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Predictor migration](0264-byte-predictor-migration.md), [Named views](0266-named-python-views.md), [Call expansion](0213-python-call-expansion.md)

## Problem

The Python training client can use the migrated model. A second
Goo package sees only `nn.Module` from `make_model()`. It loses
the types of the child layers and the logits. Declaring the same
methods on every module in each client would also affect unrelated
models in those files.

## Guide

Put this `Goo.toml` in a directory next to `workloads/`.

```toml
[package]
name = "client"

[dependencies]
predictor = { path = "../workloads/byte_predictor" }
```

Save this program as `src/main.goo`. Run `goo run` from that
directory with PyTorch installed for the selected Python host.

```rust
use predictor::model::{BytePredictor, make_model};
use predictor::batches::collate;
use python::torch;
use python::torch::Tensor;

fn embedding_weight(model: BytePredictor) -> Tensor {
  model.embedding.weight
}

fn main() {
  let row: Tensor = torch::tensor([0, 3, 4]);
  let batch = collate([row]);
  let model = make_model();
  let logits = model(**batch)["logits"];
  println(int(embedding_weight(model).numel()), int(logits.numel()));
}
```

```text
8192 768
```

The weight has 256 rows of 32 elements. Each of the three input
positions produces 256 logits. A direct `model(row)` is missing
`attention_mask`. Pass both tensors or expand the collated batch.

## Rules

- Export a `BytePredictor` view of `torch.nn.Module` from the
  `model` file and return it from `make_model`. Keep `collate`
  in `batches`. No import adds unqualified sibling names.
- Give the embedding and output layers a shared view of a callable
  module with a `Tensor` weight. Give the recurrent layer a view
  that returns a pair of tensors. Each layer is a live Python
  object. A replacement module can supply a compatible call even
  if the client never reads a weight.
- Both the module call and the bound `forward` method accept
  `input_ids` and `attention_mask` tensors. Check their results as
  `dict<str, Tensor>`. The module call runs PyTorch's outer hooks.
  Calling `forward` directly bypasses those hooks. Both paths call
  the registered children through PyTorch.
- Keep the model layout, CPU batches, optimizer, training client
  and installed Python entry points from RFC 0264. Goo uses the
  source dependency. Python uses the same wheel API as before.
  Support bytecode and native Python hosts. Wasm continues to
  reject the Python imports.

## Alternatives and costs

Naming `Embedding`, `GRU` and `Linear` as the child types would reject
a replacement such as `nn.Sequential` before it had a chance to run.
Checking the base class and the results actually used keeps PyTorch
in charge of composition. Reading a missing weight can still fail.
The extra instance checks have a runtime cost.

## Compatibility

The model can still be passed to a Goo function expecting `Module`
or `PyObject`. A caller can use a `Module` binding to keep the old
static type for overload selection. The view creates no Python
subclass. Existing state dictionaries and the optional `--goo`
path remain compatible.

## Verification

Run the guide in a separate package and reject an invalid call
without executing Python. Check inferred types with overloads.
Compare parameter identity, gradients, module hooks, direct calls,
child replacement and bad results on each host. Repeat the installed
training comparison with and without PyTorch type information.

## Open questions

A source dependency gives Goo access to the declared view. Exposing
types to consumers of a standalone wheel is a separate decision.

## Decision and evidence

Implemented after local discussion and Codex self-review. The
[predictor](../workloads/byte_predictor/src/model.goo) uses views
over `Module` so a compatible child can replace the original layer.
[Package tests](../tests/cli/python_predictor.rs) check the guide,
argument errors and inferred weights and logits. The [Python caller](../tests/fixtures/predictor_client.py)
checks direct calls, hook order, a missing weight, bad results and
exact gradients after replacing two layers.

Both [installed builds](../workloads/byte_predictor/README.md#verify-the-result)
matched all five validation reports with discovery enabled and
disabled. The [training comparison](../tests/byte_predictor.py)
also matched FP32 and FP64 gradients, parameters and AdamW state
over three updates on each host.
