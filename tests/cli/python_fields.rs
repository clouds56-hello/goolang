use super::*;

const GUIDE: &str = include_str!("../../rfcs/0265-python-attribute-signatures.md");

#[test]
fn path_fields_without_stubs() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "main.goo", rfc_sample(GUIDE, "rust"));
  for host in hosts() {
    let target = if host == "extension" { "native" } else { host };
    assert_eq!(
      success(root, &["run", "-t", target, "main.goo"]),
      rfc_sample(GUIDE, "text")
    );
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
}

#[test]
fn signatures_are_file_local_and_reads_are_live() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'client'");
  write(root, "model.py", attributes::MODEL);
  write(
    root,
    "model.pyi",
    "class Model:\n  count: str\n  history: int\n  def inner_layer(self) -> bool: ...\nclass Layer: ...",
  );
  write(
    root,
    "src/other.goo",
    r#"
use python::model::Model;
fn original(x: Model) -> (str, int, bool) { (x.count, x.history, x.inner_layer()) }
"#,
  );
  write(
    root,
    "src/main.goo",
    r#"
use python::{model, PyObject};
use python::model::{Model as Net, Layer};

multi fn inferred(_: [Layer]) -> str { "layer" }
multi fn inferred(_: [PyObject]) -> str { "dynamic" }

pub fn read(x: Net) -> (int, int, str, bool) {
  let before = x.count;
  x.count = "8";
  x.history[0] = 99;
  let inner = x.inner_layer;
  let (first, last) = x.shape;
  let current = x.current;
  if current is None { return (0n, 0n, inferred([inner]), false); };
  (before + x.count, first * last, inferred([inner]), current is x)
}
pub fn apply(x: model::Model, fetch: PyObject) -> int { x.inner_layer(fetch()$int) }
pub fn error(x: Net) -> bool { x.error }

type Sizes = (int, int);
#[pyi]
impl model::Model {
  current: Self | None;
  count: int;
  history: PyObject;
  error: bool;
  shape: Sizes;
  inner_layer: Layer;
}

#[pyi]
impl Layer {
  #[protocol(call)]
  fn call(self, _: int) -> int;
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
from pathlib import Path
import sys
sys.path.insert(0, str(Path.cwd()))
import client
from model import Model, events, failure

m = Model()
history = m.history
assert client.read(m) == (9, 12, "layer", True)
assert events == ["get", "set", "layer", "get"]
assert m.history is history and history == [99]
m.current = None
assert client.read(m) == (0, 0, "layer", False)

def fetch():
  events.append("input")
  return 4

events.clear()
assert client.apply(m, fetch) == 6
assert events == ["layer", "input", "call"]
m.inner = lambda x: x
events.clear()
try:
  client.apply(m, fetch)
except TypeError as error:
  assert "inner_layer" in str(error)
else:
  raise AssertionError("expected Layer")
assert events == ["layer"]
try:
  client.error(m)
except ValueError as error:
  assert error is failure
else:
  raise AssertionError("lost property exception")
"#,
    );
  }
}

#[test]
fn invalid_attributes_and_conflicts_are_diagnosed() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for (body, error) in [
    ("name: str; name: int;", "duplicate Python signature"),
    ("name: str; fn name(self);", "duplicate Python signature"),
    ("fn name(self); name: str;", "duplicate Python signature"),
    ("_: int;", "needs a name"),
    ("id: int = 1;", "has no initializer"),
    ("id: int", "ends with `;`"),
    ("x: [int];", "unsupported Python attribute"),
    ("x: bytearray | None;", "unsupported Python attribute"),
    ("x: (int, dict<str, str>);", "unsupported Python attribute"),
    ("x: int | i32;", "unsupported Python attribute"),
    ("x: (int) => int;", "unsupported Python attribute"),
    ("x: [int];", "unsupported Python attribute"),
  ] {
    write(
      root,
      "main.goo",
      &format!("use python::model::Model; #[pyi] impl Model {{ {body} }}"),
    );
    fails(root, &["check", "main.goo"], error);
  }
  for (expr, error) in [
    ("m.name()", "cannot call Python attribute `name`"),
    ("m.child(true)", "expected int, found bool"),
    ("m.child.current", "expected int, found str"),
  ] {
    write(
      root,
      "main.goo",
      &format!(
        r#"
use python::model::{{Model, Layer}};
#[pyi] impl Model {{ child: Layer; name: str; }}
#[pyi] impl Layer {{ current: str; #[protocol(call)] fn apply(self, _: int) -> int; }}
fn test(m: Model) -> int {{ {expr} }}
"#
      ),
    );
    fails(root, &["check", "main.goo"], error);
  }
}
