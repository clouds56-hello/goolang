use super::*;

const GUIDE: &str = include_str!("../../rfcs/0268-python-constructed-fields.md");

#[test]
fn layers_from_a_python_constructor() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "layers.py", rfc_sample(GUIDE, "python"));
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
    assert_eq!(
      String::from_utf8(output.stdout).unwrap(),
      rfc_sample(GUIDE, "text")
    );
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
  write(
    root,
    "bad.goo",
    &rfc_sample(GUIDE, "rust").replace("project(4)", "project(false)"),
  );
  fails(root, &["check", "bad.goo"], "expected int, found bool");
}

const MODEL: &str = r#"
from . import layers as api
from .layers import Layer as Block
from pathlib import Path

Path("imported").touch()

class Parent:
  def __init__(this, /, *, enable=True):
    Path("constructed").touch()
    this.first = api.Layer(2)
    this.second = Block(3)
    this.local = Local()
    this.explicit = Block(4)
    this.flag: bool = True
    if enable:
      this.extra = Block(5)
  explicit: object

class Model(Parent):
  pass

class Local:
  value: str = "ok"
"#;

#[test]
fn inherited_layers_follow_reexports_and_live_replacements() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'client'");
  write(
    root,
    "package/__init__.py",
    "from .model import Model, Local",
  );
  write(root, "package/model.py", MODEL);
  write(
    root,
    "package/layers.py",
    "from .parts import Scale as Layer",
  );
  write(root, "package/parts.py", rfc_sample(GUIDE, "python"));
  write(
    root,
    "src/main.goo",
    r#"
use python::package::{Model, Local};
use python::package::layers::Layer;
use python::PyObject;

multi fn kind(x: PyObject) -> str { "dynamic" }
multi fn kind(x: Layer) -> str { "layer" }
multi fn kind(x: Local) -> str { "local" }
pub fn run(m: Model, change: PyObject) -> (Layer, int, int, str) {
  let saved = m.first;
  assert(kind(saved) == "layer" && kind(m.second) == "layer");
  assert(kind(m.local) == "local" && m.flag);
  assert(kind(m.extra) == "dynamic" && kind(m.explicit) == "dynamic");
  change();
  (saved, saved(5), m.first(6) + m.second.factor, m.local.value.upper())
}

pub fn read(m: Model) -> int { m.first.factor }
pub fn wrong(m: Model) -> bool { PyObject::attempt(() => m.first(2)).is_err() }
"#,
  );
  write(
    root,
    "src/other.goo",
    r#"
use python::package::Model;
#[pyi] impl Model { first: str; }
#[pyi] type Count: Model { first: int; }
pub fn text(m: Model) -> str { m.first.upper() }
pub fn number(m: Count) -> int { m.first + 1n }
"#,
  );
  for args in [&["check"][..], &["build", "-t", "python"]] {
    let result = Command::new(GOO)
      .current_dir(root)
      .env("GOO_PYTHON", root.join("missing"))
      .env("PYTHONPATH", root)
      .args(["--python-version", support::python_version()])
      .args(args)
      .output()
      .unwrap();
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );
    assert!(!root.join("imported").exists() && !root.join("constructed").exists());
  }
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
from package import Model
from package.layers import Layer
import client

m = Model()
before = m.first
saved, old, new, text = client.run(m, lambda: setattr(m, "first", Layer(7)))
assert saved is before and (old, new, text) == (10, 45, "OK")
assert client.read(m) == 7
m.first = "new"
assert client.wrong(m)
assert client.text(m) == "NEW"
m.first = 6
assert client.number(m) == 7
del m.first
try:
  client.read(m)
except AttributeError:
  pass
else:
  raise AssertionError("expected a missing layer")
"#,
    );
  }
}

#[test]
fn uncertain_initialization_stays_dynamic() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "parts.py", "class Layer: pass");
  write(
    root,
    "main.goo",
    "use python::api::Model; fn bad(x: Model) -> str { x.item }",
  );
  let header = "from parts import Layer\ndef factory() -> Layer: return Layer()\nclass Model:\n";
  for (args, body) in [
    ("", "self.item = factory()"),
    ("", "self.item = missing()"),
    ("", "self.item = parts.Layer()"),
    ("", "self.item = table[0]()"),
    ("", "self.item = factory()()"),
    (", Layer", "self.item = Layer()"),
    (", /, *, Layer=None", "self.item = Layer()"),
    (", *Layer", "self.item = Layer()"),
    (", **Layer", "self.item = Layer()"),
    ("", "Layer = factory\n    self.item = Layer()"),
    ("", "from elsewhere import Layer\n    self.item = Layer()"),
    ("", "self = other\n    self.item = Layer()"),
    ("", "self.item = Layer()\n    self.item = factory()"),
    ("", "self.item = other = Layer()"),
    (
      "",
      "self.item = Layer()\n    if condition:\n      self.item = 3",
    ),
    ("", "if condition:\n      self.item = Layer()"),
    ("", "self.item = Layer()\n    for self.item in items: pass"),
    ("", "self.item = Layer()\n    self.item += 1"),
    ("", "self.item = Layer()\n    del self.item"),
    ("", "self.item = Layer()\n    setattr(self, 'item', 4)"),
    ("", "self.item = Layer()\n    self.__delattr__('item')"),
    ("", "run(x=(Layer := factory))\n    self.item = Layer()"),
    ("", "if done: return\n    self.item = Layer()"),
    ("", "self.item = Layer()\n  def __init__(self): pass"),
    ("", "self.item = Layer()\n  __init__ = replacement"),
    ("", "self.item = Layer()\n    def nested(): pass"),
  ] {
    write(
      root,
      "api.py",
      &format!("{header}  def __init__(self{args}):\n    {body}\n"),
    );
    let result = command(root, &["check", "main.goo"]);
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
      error.contains("expected str, found PyObject"),
      "{body}: {error}"
    );
  }
  for entry in [
    "  @decorate\n  def __init__(self): self.item = Layer()",
    "  def __init__(self): self.item = Layer()\n  item = None",
    "  def __init__(self): self.item = Layer()\n  def item(self): pass",
  ] {
    write(root, "api.py", &format!("{header}{entry}\n"));
    fails(root, &["check", "main.goo"], "expected str, found PyObject");
  }
  let known = format!("{header}  def __init__(self): self.item = Layer()\n");
  write(root, "api.py", &known);
  fails(
    root,
    &["check", "main.goo"],
    "expected str, found parts.Layer",
  );
  write(root, "api.pyi", &known);
  fails(root, &["check", "main.goo"], "expected str, found PyObject");
}

#[test]
fn inherit_a_constructed_field_only_with_its_initializer() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "api.py",
    r#"
class Layer: pass
class Base:
  def __init__(self):
    self.item = Layer()

class Replaced(Base):
  def __init__(self):
    self.item = Layer()
    self.item = None

class Alternate:
  def __init__(self): pass

class Mixed(Alternate, Base):
  pass

class Inherited(Base, Alternate):
  pass
"#,
  );
  for (class, found) in [
    ("Replaced", "PyObject"),
    ("Mixed", "PyObject"),
    ("Inherited", "api.Layer"),
  ] {
    write(
      root,
      "main.goo",
      &format!("use python::api::{class}; fn bad(x: {class}) -> str {{ x.item }}"),
    );
    fails(
      root,
      &["check", "main.goo"],
      &format!("expected str, found {found}"),
    );
  }
}

#[test]
fn prefer_a_proven_public_child_but_keep_an_explicit_import() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "net/__init__.py",
    "from .model import Model\nfrom .parts import Layer\nclass Other: pass",
  );
  write(root, "net/parts.py", "class Layer: pass\nclass Other: pass");
  write(
    root,
    "net/model.py",
    r#"
from .parts import Layer, Other
class Model:
  explicit: Layer
  def __init__(self):
    self.child = Layer()
    self.other = Other()
    self.explicit = Layer()
"#,
  );
  write(
    root,
    "main.goo",
    r#"
use python::net::{Model, Layer};
use python::net::parts::{Other, Layer as Internal};
fn public(x: Model) -> Layer { x.child }
fn internal(x: Model) -> Internal { x.explicit }
fn different(x: Model) -> Other { x.other }
"#,
  );
  success(root, &["check", "main.goo"]);
}

#[test]
fn annotations_and_properties_win_in_either_order() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "api.py",
    r#"
class Layer:
  pass

class Model:
  first: str

  def __init__(self):
    self.first = Layer()
    self.second = Layer()
    self.third: int = Layer()
    self.fourth = Layer()

  second: bool

  @property
  def fourth(self) -> float:
    return 1.0
"#,
  );
  write(
    root,
    "main.goo",
    r#"
use python::api::Model;
fn f(x: Model) -> (str, bool, int, float) {
  (x.first, x.second, x.third, x.fourth)
}
"#,
  );
  success(root, &["check", "main.goo"]);
}

#[test]
#[ignore = "requires installed PyTorch with annotated nn layers"]
fn torch_original_predictor_infers_layers_and_parameters() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    &format!(
      "[package]\nname = 'client'\n[python]\ntype_paths = ['.', {:?}]",
      torch_type_path()
    ),
  );
  write(
    root,
    "host.py",
    include_str!("../../examples/causal_epoch/host.py"),
  );
  write(
    root,
    "src/main.goo",
    r#"
use python::host::BytePredictor;
use python::torch::nn::{Embedding, GRU, Linear, MultiheadAttention, TransformerEncoderLayer};
use python::torch::Tensor;
use python::PyObject;

multi fn kind(x: PyObject) -> i32 { 0 }
multi fn kind(x: Embedding) -> i32 { 1 }
multi fn kind(x: GRU) -> i32 { 2 }
multi fn kind(x: Linear) -> i32 { 3 }
multi fn kind(x: Tensor) -> i32 { 4 }
multi fn kind(x: MultiheadAttention) -> i32 { 5 }

pub fn weights(block: TransformerEncoderLayer) -> (Tensor, Tensor) {
  assert(kind(block.self_attn) == 5 && kind(block.linear1) == 3);
  let attention = block.self_attn.out_proj.weight;
  let expansion = block.linear1.weight;
  assert(kind(attention) == 4 && kind(expansion) == 4);
  (attention, expansion)
}

pub fn run(model: BytePredictor, ids: Tensor) -> (Tensor, Tensor, Tensor, Tensor) {
  let layer = model.embedding;
  assert(kind(layer) == 1 && kind(model.recurrent) == 2 && kind(model.output) == 3);
  let w = model.embedding.weight;
  let v = model.output.weight;
  let direct = layer.forward(ids);
  assert(kind(w) == 4 && kind(v) == 4 && kind(direct) == 4);
  (w, v, direct, layer(ids))
}
"#,
  );
  let check = check_without_python(root);
  assert!(
    check.status.success(),
    "{}",
    String::from_utf8_lossy(&check.stderr)
  );
  assert!(!root.join("__pycache__").exists());

  // Import the original host with its real epoch dependency available.
  let epoch = concat!(env!("CARGO_MANIFEST_DIR"), "/workloads/causal_epoch");
  for host in hosts() {
    let suffix = if host == "extension" { "so" } else { "pyc" };
    success(
      root,
      &[
        "build",
        epoch,
        "-t",
        host,
        "-o",
        &format!("causal_epoch.{suffix}"),
      ],
    );
    run_python_client(
      root,
      host,
      "client",
      ".",
      include_str!("../fixtures/constructed_layers.py"),
    );
  }
}
