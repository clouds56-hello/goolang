use super::*;

const GUIDE: &str = include_str!("../../rfcs/0261-python-attribute-reads.md");

#[test]
fn path_properties() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "pathlib.pyi", rfc_sample(GUIDE, "python"));
  write(root, "main.goo", rfc_sample(GUIDE, "rust"));
  for host in hosts() {
    let target = if host == "extension" { "native" } else { host };
    assert_eq!(
      success(root, &["run", "-t", target, "main.goo"]),
      rfc_sample(GUIDE, "text")
    );
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
  write(
    root,
    "main.goo",
    "use python::pathlib::Path; fn f(folder: Path) { let n: int = folder.name; }",
  );
  fails(root, &["check", "main.goo"], "expected int, found str");
}

pub(super) const MODEL: &str = r#"
from builtins import property as prop
from typing import Self, ClassVar

events = []
failure = ValueError("failed read")

class Layer:
  def __call__(self, x: int) -> int:
    events.append("call")
    return x + 2

class Parent:
  current: "Self"
  ready: bool
  shape: tuple[int, int]
  flags: ClassVar[int] = 7
  history: list[int]
  data: bytearray
  row: tuple[dict[str, int], str]

  def __init__(this):
    this.current = this
    this.ready = True
    this.name: str = "abc"
    this.count_: int = 1
    this.shape = (2, 6)
    this.history = [2]
    this.data = bytearray(b"XY")
    this.row = ({"x": 1}, "label")
    this.inner = Layer()

  @property
  def count(self) -> int:
    events.append("get")
    return self.count_

  @count.setter
  def count(self, value: str) -> None:
    events.append("set")
    self.count_ = int(value)

  @count.deleter
  def count(self):
    del self.count_

  @prop
  def inner_layer(self) -> Layer:
    events.append("layer")
    return self.inner

  @property
  def error(self) -> bool:
    raise failure

class Model(Parent):
  pass
"#;

#[test]
fn inherited_fields_and_properties_stay_live() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "pkg/model.py", MODEL);
  write(
    root,
    "pkg/__init__.py",
    "from .model import Model as Network",
  );
  write(
    root,
    "client.goo",
    r#"
use python::pkg::Network;
use python::pkg::model::Layer;
use python::PyObject;

multi fn inferred(_: [Network]) -> str { "model" }
multi fn inferred(_: [Layer]) -> str { "layer" }
multi fn inferred(_: [PyObject]) -> str { "unknown" }

pub fn run(m: Network, fetch: PyObject) -> (str, int, int) {
  assert(m.ready);
  assert(inferred([m.current]) == "model");
  assert(m.current is m);
  assert(inferred([m.inner_layer]) == "layer");
  let first = m.count;
  m.count = "4";
  let next = m.count;
  let result = m.inner_layer(fetch()$int);
  let (a, b) = m.shape;
  (m.name.upper(), first + next, result + a * b)
}

pub fn mutate(m: Network) {
  m.history[0] = 3;
  m.data[1] = 65;
  m.row.0["x"] = 19;
  assert(inferred([m.flags]) == "unknown");
}

pub fn read(m: Network) -> int { m.count }
pub fn error(m: Network) -> bool { m.error }
pub fn checked(m: Network) -> bool { PyObject::attempt(() => m.current).is_ok() }
"#,
  );
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      "client.goo",
      r#"
import sys
from pathlib import Path
sys.path.insert(0, str(Path.cwd()))
from pkg.model import events, failure, Model, Parent
import client

def fetch():
  events.append("fetch")
  return 3

m = Model()
assert client.run(m, fetch) == ("ABC", 5, 17)
assert events == ["layer", "get", "set", "get", "layer", "fetch", "call"], events
client.mutate(m)
assert m.history == [3] and m.data == b"XA" and m.row[0] == {"x": 19}
assert client.checked(m)
m.current = Parent()
assert not client.checked(m)
m.count_ = False
try:
  client.read(m)
except (TypeError, ValueError) as error:
  assert "count" in str(error)
else:
  raise AssertionError("stale field type")
try:
  client.error(m)
except ValueError as error:
  assert error is failure
else:
  raise AssertionError("lost getter exception")
"#,
    );
  }
}

#[test]
fn check_field_invocations_and_leave_shadowed_types_dynamic() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "model.py", MODEL);
  for (expr, error) in [
    ("m.inner_layer(false)", "expected int, found bool"),
    ("m.count()", "cannot call Python attribute `count`"),
    ("m.history", "expected int, found PyList<int>"),
  ] {
    write(
      root,
      "main.goo",
      &format!("use python::model::Model; fn bad(m: Model) -> int {{ {expr} }}"),
    );
    fails(root, &["check", "main.goo"], error);
  }
  write(
    root,
    "custom.pyi",
    r#"
from model import Parent
class Different(Parent):
  ready: str
  name = None
  @decorator
  @property
  def count(self) -> str: ...
  @property
  def error(self, extra) -> int: ...
  shape: str
  shape: int
  current: str
"#,
  );
  write(
    root,
    "main.goo",
    r#"
use python::custom::Different;
use python::PyObject;
#[pyi] impl Different { fn current(self) -> int; }
fn dynamic(x: Different) -> [PyObject] { [x.name, x.count, x.error, x.shape, x.current] }
fn known(x: Different) -> (str, int) { (x.ready.upper(), x.current()) }
"#,
  );
  success(root, &["check", "main.goo"]);
}
