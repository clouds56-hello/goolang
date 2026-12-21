# RFC 0282 · Carry typed epoch reports into rotary training

**Status** Proposed
**Opened** 2026-12-21
**Related work** [Goo predictor client](0267-byte-predictor-view.md), [Epoch reporters](0280-causal-epoch-reporters.md), [Literal Python keys](0281-python-literal-key-signatures.md)

## Problem

The [causal epoch](../workloads/causal_epoch/src/metrics.goo)
computes counts and means in Goo, then returns a Python dictionary.
The [rotary experiment](../workloads/rotary_train/src/experiment.goo)
converts `tokens`, `loss` and `correct` back to Goo scalars. The
[loss profiler](../workloads/loss_profile/src/main.goo) makes similar
conversions. A conversion such as `int(report["tokens"])` can accept
a string or a boolean and hide a bad report.

The Python training loop, update hooks and saved progress all use
ordinary dictionaries. A Goo consumer needs the types without a
second schema or a change to those objects.

## Guide

In a directory next to `workloads/`, create `Goo.toml`.

```toml
[package]
name = "client"

[dependencies]
causal_epoch = { path = "../workloads/causal_epoch" }
predictor = { path = "../workloads/byte_predictor" }
```

Save the following as `src/main.goo`. With PyTorch installed, run
`goo run -t python` or `goo run -t native` in that directory.

```rust
use causal_epoch::evaluation::evaluate;
use causal_epoch::metrics::EpochReport;
use predictor::batches::collate;
use predictor::model::make_model;
use python::{builtins as py, torch};
use python::torch::Tensor;

fn display(report: EpochReport) {
  let loss = report["loss"];
  println(report["tokens"], report["updates"], loss >= 0.0);
}

fn main() {
  let row: Tensor = torch::tensor([0, 3, 4]);
  let batches = py::list([collate([row])]);
  match evaluate(make_model(), batches) {
    Result::Ok(report) => display(report),
    Result::Err(reason) => println(reason),
  }
}
```

```text
2 0 true
```

Three input tokens give two next-token targets. Evaluation performs
zero updates. The final value checks that the loss is nonnegative.
Declaring `let loss: int = report["loss"];` fails during checking
because the value is a `float`.

## Rules

- Export `causal_epoch::metrics::EpochReport` as a public
  `#[pyi]` view of `builtins.dict`. Declare `batches`, `rows`,
  `tokens`, `correct` and `updates` as `int`. Declare `loss` and
  `accuracy` as `float`. Check the dictionary once when constructing
  the report. Goo checks each declared value when read.
- `Progress.report()`, `train_epoch` and `evaluate` return
  `Result<EpochReport, str>`. `train_parallel_epoch` keeps its
  Python exception channel and returns `Result<EpochReport, PyObject>`.
  Pass the group report directly to the checked `on_update`
  function. Retain the existing argument validation order, observer
  timing, means weighted by scored targets and empty-input errors.
- Use the report across the rotary assessment and checkpoint writer.
  Check the target count before printing. Keep the loss format,
  accuracy calculation and training decisions unchanged. Read the
  same typed keys in the loss profiler.
- Saved complete reports must still be exact built-in dictionaries.
  Require the original scalar types, counts, valid number of correct
  predictions, finite nonnegative loss and matching accuracy.
  Missing or ill-typed fields must still produce `invalid checkpoint progress`.
  A partial checkpoint stores sums and has a different schema.
  Keep its validation separate.
- Keep the public Python signatures, exceptions, dictionary keys,
  values and serialization format on both Python hosts. No new
  Python file, runtime class or dependency is needed. These packages
  continue to require a Python host.

## Alternatives and costs

Repeating the conversions in each consumer makes the caller choose
a type and can coerce invalid values. A Goo struct would need a
separate Python representation at each public boundary. A view
keeps one live dictionary and adds a class check at construction
and a checked result on each typed read. It makes no guarantee about
keys that have yet to be read.

## Compatibility

A Goo caller can infer the result, name `EpochReport` or widen a
successful value to `PyObject`. Update explicit result types that
previously wrapped `PyObject`. Python callers can still retain and
mutate a report. Later Goo reads see those changes and can raise
`KeyError` or `TypeError`. A different report is produced for each
completed group or epoch.

## Verification

Check the guide, all seven fields and incorrect types from a separate
package without importing Python. Run the guide and a training and
evaluation client with PyTorch on both hosts. Verify live identity,
updated values, error handling and the distributed optimizer path.
Compare the rotary logs, complete saved state and restarts against
the previous build and the Python reference. Reject malformed
reports without replacing the last good checkpoint.

## Open questions

Completion scoring returns different summary and per-row keys.
Those reports can be considered separately.

## Decision and evidence

Awaiting implementation and review.
