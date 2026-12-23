use super::*;

const GUIDE: &str = include_str!("../../rfcs/0290-python-sequence-reads.md");
const SOURCE: &str = include_str!("../fixtures/sequence_source.py");

#[test]
fn sequence_guide_only_loads_the_endpoints() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "batches.py", rfc_sample(GUIDE, "python"));
  write(root, "main.goo", rfc_sample(GUIDE, "rust"));
  for host in hosts() {
    check_python_guide(root, host, rfc_sample(GUIDE, "text"));
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
}

#[test]
fn live_sequence_reads_and_iteration_use_the_original_object() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "Goo.toml", "[package]\nname='client'");
  write(root, "sequence_source.py", SOURCE);
  write(
    root,
    "src/main.goo",
    include_str!("../fixtures/sequence_reads.goo"),
  );
  write(
    root,
    "src/local.goo",
    r#"
use python::collections::abc::Sequence;
#[pyi] impl Sequence {
  #[protocol(getitem)] fn find(self, _: str) -> str;
}
pub fn local(xs: Sequence<int>) -> str { xs["name"].upper() }
"#,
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
      include_str!("../fixtures/sequence_reads.py"),
    );
  }
}

#[test]
fn typed_reads_distinguish_sequence_iterable_and_list() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "sequence_source.py", SOURCE);
  for (source, error) in [
    ("type Bad = Sequence<int, str>;", "expects 1 type arguments"),
    (
      "type Bad = Sequence<[int]>;",
      "unsupported Python sequence item type",
    ),
    (
      "type Bad = Sequence<bytearray>;",
      "unsupported Python sequence item type",
    ),
    (
      "fn f(xs: Numbers) { xs[\"first\"]; }",
      "expected int, found str",
    ),
    (
      "fn f(xs: Numbers) -> str { xs[0] }",
      "expected str, found int",
    ),
    (
      "fn f(xs: Numbers) -> [str] { [n for n in xs] }",
      "expected str, found int",
    ),
    ("fn f(xs: Numbers) -> [int] { xs }", "expected [int]"),
    (
      "fn f(xs: [int]) -> Numbers { xs }",
      "expected collections.abc.Sequence<int>",
    ),
    (
      "fn f(xs: Iterable<int>) -> Numbers { xs }",
      "expected collections.abc.Sequence<int>",
    ),
    (
      "fn f(xs: Numbers) -> Iterable<str> { xs }",
      "expected collections.abc.Iterable<str>",
    ),
    (
      "fn f(xs: Sequence<str>) { api::count(xs); }",
      "expected collections.abc.Sequence<int>",
    ),
    (
      "fn f(xs: Iterable<str>) { api::count(xs); }",
      "expected collections.abc.Sequence<int>",
    ),
    (
      "fn f(xs: Iterable<int>) { api::count(xs); }",
      "expected collections.abc.Sequence<int>",
    ),
    (
      "fn f() { api::count([\"x\"]); }",
      "expected collections.abc.Sequence<int>",
    ),
    (
      "fn f() { api::count((2, \"a\")); }",
      "expected collections.abc.Sequence<int>",
    ),
    (
      "fn f() { api::count({\"id\": 12}); }",
      "expected collections.abc.Sequence<int>",
    ),
    (
      "fn f() { api::lengths([[\"s\"]]); }",
      "expected PyList<collections.abc.Sequence<int>>",
    ),
    (
      "fn f(x: PyObject) { x$(Numbers | Sequence<str>); }",
      "unsupported",
    ),
    ("fn f(x: PyObject) { x$(Numbers | [int]); }", "unsupported"),
    (
      "fn f(x: PyObject) { x$(Numbers | (int, int)); }",
      "unsupported",
    ),
    (
      "fn f(x: PyObject) { x$(Numbers | bytearray); }",
      "unsupported",
    ),
  ] {
    write(
      root,
      "main.goo",
      &format!(
        "use python::{{sequence_source as api, PyObject}}; use python::collections::abc::{{Sequence, Iterable}}; type Numbers = Sequence<int>;\n{source}"
      ),
    );
    fails(root, &["check", "main.goo"], error);
  }
}

#[test]
#[ignore = "requires CPU PyTorch"]
fn torch_subset_infers_live_indices_from_installed_sources() {
  let (_, section) = include_str!("../../docs/python.md")
    .split_once("## Read a live Python sequence")
    .unwrap();
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    &format!(
      "[package]\nname='subset'\n[python]\ntype_paths=[{:?}]",
      torch_type_path()
    ),
  );
  let program = rfc_sample(section, "rust");
  write(
    root,
    "src/main.goo",
    &program.replace("(int, int)", "(int, str)"),
  );
  fails(root, &["check"], "expected str, found int");
  write(root, "src/main.goo", program);
  let script = format!(
    r#"import sys
sys.path.insert(0, ".")
{}
big = range(1_000_000)
assert limits(Subset(big, big)) == (0, 999_999)
"#,
    rfc_sample(section, "python")
  );
  for host in hosts() {
    run_python_client(root, host, "subset", ".", &script);
  }
}

#[test]
#[ignore = "requires CPU PyTorch"]
fn torch_sequence_access_keeps_gradients_and_aliases() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(
    root,
    "Goo.toml",
    &format!(
      "[package]\nname='client'\n[python]\ntype_paths=['.', {:?}]",
      torch_type_path()
    ),
  );
  write(
    root,
    "dataset.pyi",
    "from torch import Tensor\nfrom typing import Sequence\ndef select(rows: Sequence[Tensor]) -> Sequence[Tensor]: ...\n",
  );
  write(
    root,
    "src/main.goo",
    r#"
use python::collections::abc::Sequence;
use python::torch::Tensor;
use python::dataset;

pub fn ends(rows: Sequence<Tensor>) -> (Tensor, Tensor) {
  let data = dataset::select(rows);
  (data[0], data[-1])
}
"#,
  );
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      ".",
      r#"
import sys
import torch
from types import ModuleType

sys.path.insert(0, ".")
dataset = ModuleType("dataset")
seen = []
dataset.select = lambda rows: seen.append(rows) or rows
sys.modules["dataset"] = dataset
import client

first, last = (torch.tensor(x, requires_grad=True) for x in (3., 5.))
rows = [first, object(), last]
a, b = client.ends(rows)
assert len(seen) == 1 and seen[0] is rows
assert a is first and b is last
(a * b).backward()
assert first.grad.item() == 5 and last.grad.item() == 3
rows[0] = last
assert client.ends(rows)[0] is last
rows[-1] = object()
try:
  client.ends(rows)
except TypeError:
  pass
else:
  raise AssertionError("expected the final Tensor to be checked")
"#,
    );
  }
}
