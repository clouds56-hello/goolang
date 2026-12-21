use super::*;

const GUIDE: &str = include_str!("../../rfcs/0285-python-mapping-reads.md");
const STUB: &str = include_str!("../fixtures/mapping_api.pyi");

#[test]
fn mapping_guide_checks_reads_and_defaults() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "batches.py", rfc_sample(GUIDE, "python"));
  write(root, "main.goo", rfc_sample(GUIDE, "rust"));
  for host in hosts() {
    let target = if host == "extension" { "native" } else { host };
    let output = Command::new(GOO)
      .current_dir(root)
      .env("PYTHONPATH", root)
      .args([
        "--python-version",
        support::python_version(),
        "run",
        "-t",
        target,
        "main.goo",
      ])
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, rfc_sample(GUIDE, "text").as_bytes());
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
}

#[test]
fn live_annotations_do_not_probe_a_python_mapping() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "mapping_api.pyi", STUB);
  write(root, "Goo.toml", "[package]\nname='client'");
  write(
    root,
    "src/local.goo",
    r#"
use python::collections::abc::Mapping;

#[pyi] impl Mapping {
  #[protocol(getitem)] fn at(self, _: str) -> str;
  fn get(self, _: str) -> str;
}

pub fn local(row: Mapping<str, int>) -> str { row["id"].upper() + row.get("id").lower() }
"#,
  );
  write(
    root,
    "src/main.goo",
    include_str!("../fixtures/python_mappings.goo"),
  );
  let check = check_without_python(root);
  assert!(
    check.status.success(),
    "{}",
    String::from_utf8_lossy(&check.stderr)
  );
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      ".",
      include_str!("../fixtures/python_mappings.py"),
    );
  }
}

#[test]
fn mapping_contracts_distinguish_keys_values_and_snapshots() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "mapping_api.pyi", STUB);
  for (source, error) in [
    ("fn f(m: Mapping<str>) {}", "expects 2 type arguments"),
    (
      "fn f(m: Mapping<str, [int]>) {}",
      "unsupported Python mapping value type",
    ),
    (
      "fn f(m: Mapping<bytearray, int>) {}",
      "unsupported Python mapping key type",
    ),
    ("fn f(m: Counts) -> int { m[0] }", "expected str"),
    ("fn f(m: Counts) -> int { m.get(2, 0) }", "expected str"),
    ("fn f(m: Counts) { m.get(0, [1, 2]); }", "expected str"),
    (
      "fn f(m: Mapping<str, PyObject>) { m.get(0); }",
      "expected str",
    ),
    (
      "fn f(m: Counts) -> int { m.get(\"x\") }",
      "expected int, found",
    ),
    (
      "fn f(m: Counts) -> str { m[\"x\"] }",
      "expected str, found int",
    ),
    (
      "fn f(m: Counts) -> [int] { [k for k in m] }",
      "expected int, found str",
    ),
    (
      "fn f(m: Counts) -> [str] { [v for v in m.values()] }",
      "expected str, found int",
    ),
    (
      "fn f(m: Mapping<int, int>) { api::mirror(m); }",
      "expected collections.abc.Mapping<str, int>",
    ),
    (
      "fn f() { api::mirror({\"x\": false}); }",
      "expected collections.abc.Mapping<str, int>",
    ),
    (
      "fn f() { api::objects({3: true}); }",
      "expected collections.abc.Mapping<str, PyObject>",
    ),
    (
      "fn f() { api::total([{\"steps\": \"many\"}]); }",
      "expected [collections.abc.Mapping<str, int>]",
    ),
    (
      "fn f(m: Counts) -> dict<str, int> { m }",
      "expected dict<str, int>",
    ),
    (
      "fn f(m: dict<str, int>) -> Counts { m }",
      "expected collections.abc.Mapping<str, int>",
    ),
    (
      "fn f(x: PyObject) { x$(Counts | Mapping<str, str>); }",
      "unsupported",
    ),
    (
      "fn f(x: PyObject) { x$(Counts | dict<str, int>); }",
      "unsupported",
    ),
  ] {
    write(
      root,
      "bad.goo",
      &format!(
        "use python::{{mapping_api as api, PyObject}};\nuse python::collections::abc::Mapping;\n\
          type Counts = Mapping<str, int>;\n{source}"
      ),
    );
    fails(root, &["check", "bad.goo"], error);
  }
}

#[test]
#[ignore = "requires CPU PyTorch with a Mapping[str, Any] load_state_dict parameter"]
fn mapping_batch_preserves_live_tensors_and_gradients() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    &format!(
      "[package]\nname='training'\n[python]\ntype_paths = ['.', {:?}]",
      torch_type_path()
    ),
  );
  write(
    root,
    "batch_views.py",
    r#"
from typing import Mapping
from torch import Tensor

def read(source) -> Mapping[str, Tensor]:
  return source
"#,
  );
  let (_, guide) = include_str!("../../docs/python.md")
    .split_once("## Read a live Python mapping")
    .unwrap();
  let source = format!(
    r#"{}
use python::batch_views;
use python::torch::nn::Linear;

pub fn select(source, name: str) -> Tensor {{ batch_views::read(source)[name] }}

pub fn restore(layer: Linear, state) {{ layer.load_state_dict(state); }}

pub fn annotated(model, source, name: str) -> Tensor {{
  let batch = batch_views::read(source);
  loss(model, batch, name)
}}
"#,
    rfc_sample(guide, "rust")
  );
  write(root, "src/main.goo", &source);
  for host in hosts() {
    run_python_client(
      root,
      host,
      "training",
      ".",
      r#"
from collections.abc import Mapping
import sys
import torch

sys.path.insert(0, ".")
import training


class Batch(Mapping):
  def __getitem__(self, key):
    reads.append(key)
    return fields[key]

  def __len__(self):
    raise AssertionError("requested all fields")

  def __iter__(self):
    raise AssertionError("eager iteration")


batch = Batch()
reads = []
fields = {"x": torch.tensor([1., 2.], requires_grad=True), "unused": object()}
assert training.select(batch, "x") is fields["x"]
assert reads == ["x"]
model = torch.nn.Linear(2, 1)
inputs = []
model.register_forward_pre_hook(lambda module, args: inputs.append(args[0]))
for labeled, run in ((False, training.loss), (True, training.annotated)):
  if labeled:
    fields["target"] = torch.tensor([5.])
    fields["x"] = torch.tensor([2., 3.], requires_grad=True)
  reads.clear()
  inputs.clear()
  got = run(model, batch, "x")
  assert reads == ["x", "target"]
  assert len(inputs) == 1 and inputs[0] is fields["x"]
  y = model(fields["x"])
  want = (y - fields["target"]).square().mean() if labeled else y.sum()
  variables = (fields["x"], *model.parameters())
  assert torch.equal(got, want)
  for a, b in zip(torch.autograd.grad(got, variables), torch.autograd.grad(want, variables)):
    assert torch.equal(a, b)

inputs.clear()
try:
  training.loss(model, batch, "unused")
except TypeError as error:
  assert "Tensor" in str(error) and not inputs
else:
  raise AssertionError("a selected field must hold a tensor")


class Layer(torch.nn.Linear):
  def load_state_dict(self, state, *args, **kwargs):
    received.append(state)
    return super().load_state_dict(state, *args, **kwargs)


received = []
state = model.state_dict()
layer = Layer(2, 1)
training.restore(layer, state)
assert len(received) == 1 and received[0] is state
assert all(torch.equal(state[k], value) for k, value in layer.state_dict().items())
try:
  training.restore(layer, [])
except TypeError:
  assert len(received) == 1
else:
  raise AssertionError("a non-mapping must fail before the user override")
"#,
    );
  }
  write(
    root,
    "src/bad.goo",
    r#"
use python::torch::nn::Linear;
fn invalid(layer: Linear) { layer.load_state_dict({7: 2}); }
"#,
  );
  fails(
    root,
    &["check", "."],
    "expected collections.abc.Mapping<str, PyObject>",
  );
}
