use super::*;

#[path = "python_assigned.rs"]
mod assigned;
#[path = "python_attributes.rs"]
mod attributes;
#[path = "python_constructors.rs"]
mod constructors;
#[path = "python_cursor_calls.rs"]
mod cursor_calls;
#[path = "python_dynamic.rs"]
mod dynamic;
#[path = "python_enumerate_zip.rs"]
mod enumerate_zip;
#[path = "python_epoch.rs"]
mod epoch;
#[path = "python_fields.rs"]
mod fields;
#[path = "python_inheritance.rs"]
mod inheritance;
#[path = "python_items.rs"]
mod items;
#[path = "python_iterables.rs"]
mod iterables;
#[path = "python_iterators.rs"]
mod iterators;
#[path = "python_literal_keys.rs"]
mod literal_keys;
#[path = "python_literals.rs"]
mod literals;
#[path = "live_containers.rs"]
mod live_containers;
#[path = "python_mappings.rs"]
mod mappings;
#[path = "python_metaclasses.rs"]
mod metaclasses;
#[path = "python_overloads.rs"]
mod overloads;
#[path = "python_predictor.rs"]
mod predictor;
#[path = "python_sequence_reads.rs"]
mod sequence_reads;
#[path = "shared_dictionaries.rs"]
mod shared_dictionaries;
#[path = "python_typed_dicts.rs"]
mod typed_dicts;
#[path = "python_unions.rs"]
mod unions;
#[path = "python_views.rs"]
mod views;

const GUIDE: &str = include_str!("../../rfcs/0259-python-type-sources.md");
const SUPPORT: &str = include_str!("../fixtures/pyi_support.pyi");

fn check_without_python(root: &Path) -> Output {
  Command::new(GOO)
    .current_dir(root)
    .env("GOO_PYTHON", root.join("unavailable"))
    .args(["check", "--python-version", "3.14"])
    .output()
    .unwrap()
}

pub(super) fn hosts() -> impl Iterator<Item = &'static str> {
  ["python", "extension"]
    .into_iter()
    .filter(|&target| target == "python" || goolang::native::check_host().is_ok())
}

// A Python module next to the Goo caller supplies both annotations
// at compile time and the real implementation when the guide runs.
fn check_python_guide(root: &Path, host: &str, expected: &str) {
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
    "{target}: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(output.stdout, expected.as_bytes(), "{target}");
}

#[test]
fn sidecar_guide() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "math.pyi", rfc_sample(GUIDE, "python"));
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
    "bad.goo",
    "use python::math; fn f() { math::isqrt(n: 81); }",
  );
  fails(root, &["check", "bad.goo"], "unknown keyword `n`");
}

#[test]
fn sidecar_matches_local_signatures_on_both_hosts() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  // The same client exercises dispatch, evaluation order, keyword
  // omission, identity and wrong results with each source of signatures.
  let (program, _) = include_str!("../fixtures/pyi_calls.goo")
    .split_once("#[pyi]")
    .unwrap();
  write(root, "pyi_support.pyi", SUPPORT);
  write(
    root,
    "pyi_calls.goo",
    &format!("use python::pyi_support::offset as shift;\n{program}"),
  );
  for target in hosts() {
    run_python_client(
      root,
      target,
      "pyi_calls",
      "pyi_calls.goo",
      include_str!("../fixtures/pyi_calls.py"),
    );
  }
}

#[test]
fn fixed_signatures_check_labels_types_and_defaults() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "pyi_support.pyi", SUPPORT);
  for (expr, message) in [
    ("Layer(2)", "missing argument `out_features`"),
    ("Layer(false, 2)", "expected int, found bool"),
    ("Layer(2, 2).forward(1)", "expected pyi_support.Tensor"),
    ("layer(true)", "expected pyi_support.Tensor"),
    ("layer.forward(x: x)", "unknown keyword `x`"),
    ("layer.score(1, 2)", "too many positional arguments"),
    ("layer.score(a: 1)", "unknown keyword `a`"),
    ("layer.score()", "missing argument 1"),
    ("adjust(x, amount: false)", "expected int, found bool"),
    ("adjust(x, value: x)", "already supplied positionally"),
    ("Tensor(2).copy().item(3)", "too many positional arguments"),
  ] {
    write(
      root,
      "bad.goo",
      &format!(
        "use python::pyi_support::{{Layer, Tensor, adjust}}; fn f(layer: Layer, x: Tensor) {{ {expr}; }}"
      ),
    );
    fails(root, &["check", "bad.goo"], message);
  }
}

#[test]
fn inline_reexports_are_static_and_keep_the_public_class() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'app'");
  write(root, "src/lib/__init__.py", "from .parts import *\n");
  write(
    root,
    "src/lib/parts/__init__.py",
    r#"
from .layer import Model as Layer, Width, score, width
__all__ = ["Layer", "Width", "score", "width"]
"#,
  );
  write(
    root,
    "src/lib/models.py",
    r#"
class Tensor:
  def value(self) -> int:
    return 42
"#,
  );
  write(
    root,
    "src/lib/parts/layer.py",
    r#"
from __future__ import annotations
from .. import models as m
from ..models import Tensor as Input
from pathlib import Path
Path("executed").touch()

def score(x: Input, /, message: str, *, bias: bool, scale: int = 2) -> tuple[int, str]:
  return x.value() * scale, message

class Width:
  def __init__(self, value: int) -> None:
    self.value = value

def width(x: Width) -> Width:
  return x

class Model:
  def forward(self, x: "Input") -> m.Tensor:
    return x

  def copy(self) -> "Model":
    return self

  def __init__(self, size: Width) -> None:
    self.size = size
"#,
  );
  write(
    root,
    "src/main.goo",
    r#"
use python::lib;
use python::lib::Layer;
use python::lib::models::Tensor;
use python::builtins as py;
use python::PyObject;

multi fn inferred(_: [Tensor]) -> str { "typed" }
multi fn inferred(_: [PyObject]) -> str { "dynamic" }
fn identity(x: Layer) -> Layer { x }
fn main() {
  let n: i32 = 2;
  let w: lib::Width = lib::width(lib::Width(n));
  let layer = lib::Layer(w);
  let x = Tensor();
  let y = identity(layer.copy()).forward(x);
  let (n, text) = lib::score(y, py::str("ok"), bias: false);
  println(inferred([y]), n + 1n, text, y.value());
}
"#,
  );
  for args in [
    &["check"][..],
    &["build", "-t", "python"],
    &["test", "-t", "python", "--list"],
  ] {
    let output = Command::new(GOO)
      .current_dir(root)
      .env("GOO_PYTHON", root.join("absent-interpreter"))
      .env("PYTHONPATH", root.join("src"))
      .args(["--python-version", support::python_version()])
      .args(args)
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    assert!(!root.join("executed").exists());
    assert!(!root.join("src/lib/__pycache__").exists());
  }
  for host in hosts() {
    let target = if host == "extension" { "native" } else { host };
    let output = Command::new(GOO)
      .current_dir(root)
      .env("PYTHONPATH", root.join("src"))
      .args([
        "--python-version",
        support::python_version(),
        "run",
        "-t",
        target,
      ])
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"typed 85 ok 42\n");
    assert!(root.join("executed").exists());
  }
  write(
    root,
    "src/bad.goo",
    "use python::lib; fn bad() { lib::score(lib::models::Tensor(), \"msg\"); }",
  );
  fails(root, &["check"], "missing argument `bias`");
}

#[test]
fn file_local_signatures_win_per_operation() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname = 'app'");
  write(
    root,
    "stubs/lib.pyi",
    r#"
def size(n: int) -> int: ...

class Layer:
  def __init__(self, n: int): ...
  def first(self, x: int) -> int: ...
  def second(self, x: int) -> int: ...
"#,
  );
  write(
    root,
    "src/app.goo",
    r#"
use python::lib;
use python::lib::{Layer, size as measure};
use python::PyObject;

fn result() -> str { measure(true) }
fn special() -> str { Layer(1).first(true) }
fn ordinary() -> int { Layer(1).second(42) }
fn local(measure: PyObject) -> PyObject { measure("shadow") }
#[pyi] fn lib::size(x: bool) -> str;
#[pyi] impl Layer { fn first(self, x: bool) -> str; }
"#,
  );
  write(
    root,
    "src/other.goo",
    r#"
fn second() -> int {
  use python::lib::{Layer, size};
  size(Layer(1).first(3))
}
"#,
  );
  success(root, &["check"]);
  write(
    root,
    "src/bad.goo",
    r#"
use python::lib::Layer;
#[pyi] impl Layer { fn extra(self); }
fn f() { Layer(true); }
"#,
  );
  fails(root, &["check"], "expected int, found bool");
  write(root, "src/bad.goo", "fn f() { size(1); }");
  fails(root, &["check"], "unknown function `size`");
}

#[test]
fn each_package_controls_discovery_and_precedence() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let manifest = "[package]\nname = 'app'\n[dependencies]\nhelper = { path = 'dep' }";
  write(root, "Goo.toml", manifest);
  write(
    root,
    "dep/Goo.toml",
    "[package]\nname = 'helper'\n[python]\ntype_paths = ['../types', 'library']",
  );
  write(root, "types/lib.py", "def score(x: str) -> str: ...");
  write(
    root,
    "dep/library/lib.pyi",
    "def score(x: bool) -> bool: ...",
  );
  write(root, "dep/lib.pyi", "def score() -> None: ...");
  write(
    root,
    "dep/src/main.goo",
    r#"
use python::lib;
pub fn from_dep() -> str { lib::score("dep") }
"#,
  );
  write(root, "lib.pyi", "def score(x: str) -> str: ...");
  write(root, "stubs/lib.py", "def score(x: bool) -> bool: ...");
  write(root, "stubs/lib.pyi", "def score(x: int) -> int: ...");
  write(
    root,
    "src/main.goo",
    r#"
use helper::from_dep;
use python::lib;
fn score() -> int { lib::score(42) }
fn label() -> str { from_dep() }
"#,
  );
  success(root, &["check"]);
  write(
    root,
    "Goo.toml",
    &format!("{manifest}\n[python]\ntype_paths = []"),
  );
  fails(root, &["check"], "expected int, found PyObject");
  write(
    root,
    "src/main.goo",
    r#"
use python::{PyObject, lib};
fn score() -> PyObject { lib::score(false) }
"#,
  );
  success(root, &["check"]);
  write(
    root,
    "Goo.toml",
    &format!("{manifest}\n[python]\ntype_paths = ['']"),
  );
  fails(root, &["check"], "empty path in python.type_paths");
}

#[test]
fn dynamic_when_sources_or_annotations_are_unreliable() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "other.py", "def f() -> int: ...");
  write(root, "other.pyi", "not valid syntax\n");
  write(root, "loop_a.py", "from loop_b import f");
  write(root, "loop_b.py", "from loop_a import f");
  write(root, "left.pyi", "def f() -> int: ...");
  write(root, "right.pyi", "def f() -> str: ...");
  write(root, "many.pyi", "from left import *\nfrom right import *");
  write(
    root,
    "filtered.pyi",
    "def f() -> int: ...\n__all__ = ('g',)",
  );
  write(root, "visible.pyi", "from filtered import *");
  write(
    root,
    "large.pyi",
    &format!("def f() -> int: ...\n#{}", "x".repeat(2 * 1024 * 1024)),
  );
  write(
    root,
    "deep.py",
    &format!(
      "def f() -> {}int{}: ...",
      "list[".repeat(80),
      "]".repeat(80)
    ),
  );
  write(
    root,
    "lib.py",
    r#"
from typing import Any, overload
# def invented() -> int: ...
text = "def invented() -> int: ..."

@overload
def over(x: int) -> int: ...
@overload
def over(x: str) -> str: ...
def over(x):
  return x

def duplicate() -> int: ...
def duplicate() -> str: ...

def unsupported() -> dict[int, NotAClass]: ...
def nested() -> list[NotAClass]: ...
def uncertain() -> Any: ...
def union() -> int | Any: ...
def untyped(x):
  return x

def convert(x: Any, label, unk: "Missing") -> int: ...
def star(*values: int) -> int: ...
def keys(**kwargs) -> int: ...
def plain(x: int): ...
def malformed() -> "X[": ...

@wrapper
def decorated() -> int: ...

async def later() -> int: ...

def generate() -> int:
  yield 1

def Uppercase(x):
  return x
"#,
  );
  write(
    root,
    "main.goo",
    r#"
use python::{lib, PyObject, other, loop_a, many, visible, deep, large, absent};
fn dynamic() -> [PyObject] {
  [
    other::f(), loop_a::f(), many::f(), visible::f(), deep::f(), large::f(),
    absent::missing(), lib::invented(), lib::over(false), lib::duplicate(),
    lib::unsupported(), lib::nested(), lib::uncertain(), lib::union(),
    lib::untyped(), lib::plain(4), lib::malformed(), lib::decorated(),
    lib::later(), lib::generate(), lib::Uppercase(1)
  ]
}
fn known() -> int {
  lib::convert(1, "x", false) + lib::star(1, 2) + lib::keys(extra: "ok")
}
"#,
  );
  success(root, &["check", "main.goo"]);
}

fn torch_type_path() -> String {
  package_type_path("torch")
}

pub(super) fn package_type_path(name: &str) -> String {
  // Only the test runner chooses an interpreter and locates its installation.
  let result = Command::new(goolang::python::interpreter())
    .args([
      "-I",
      "-c",
      "import importlib.util, pathlib, sys\nprint(pathlib.Path(importlib.util.find_spec(sys.argv[1]).origin).parents[1])",
      name,
    ])
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

#[test]
#[ignore = "requires an installed PyTorch with annotated Linear.forward"]
fn torch_annotations_preserve_hooks_and_gradients() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    &format!(
      "[package]\nname = 'linear'\n[python]\ntype_paths = [{:?}]",
      torch_type_path()
    ),
  );
  let guide = GUIDE
    .split("```rust\n")
    .nth(2)
    .unwrap()
    .split("```")
    .next()
    .unwrap();
  write(root, "src/main.goo", guide);
  for host in hosts() {
    let target = if host == "extension" { "native" } else { host };
    assert_eq!(success(root, &["run", "-t", target]), "6\n");
  }
  write(
    root,
    "src/main.goo",
    r#"
use python::torch::Tensor;
use python::torch::nn::{Linear, CrossEntropyLoss};
use python::PyObject;

// A list keeps the inferred element type available to the assertion.
multi fn inferred(_: [Tensor]) -> bool { true }
multi fn inferred(_: [Linear]) -> bool { true }
multi fn inferred(_: [PyObject]) -> bool { false }

multi fn is_tensor(x: Tensor) -> bool { true }
multi fn is_tensor(x: PyObject) -> bool { false }

pub fn compare(layer: Linear, x: Tensor) -> (Tensor, Tensor) {
  assert(inferred([Linear(3, 2, bias: false)]));
  let active = layer.train(mode: false);
  assert(inferred([active]) && active is layer);
  assert(inferred([layer.eval()]));
  assert(!active.training && inferred([active.weight]));
  let weight = layer.eval().weight;
  assert(weight is (layer.weight) && inferred([weight]));
  assert(layer.train().training);
  layer.eval();
  let moved = layer.to(x);
  assert(inferred([moved]) && moved is layer);
  assert(inferred([layer.to(tensor: x, non_blocking: false)]));
  let direct = moved.eval().forward(x);
  let called = layer(x);
  assert(inferred([direct]) && !inferred([called]));
  assert(is_tensor(direct) && is_tensor(called));
  (direct, called$Tensor)
}

pub fn loss(input: Tensor, target: Tensor, weight: Tensor | None) -> (Tensor, Tensor | None) {
  let criterion = CrossEntropyLoss(weight: weight);
  let saved = criterion.weight;
  if saved is not None { assert(inferred([saved])); };
  (criterion.forward(input, target), saved)
}

pub fn saved(layer: Linear, x: Tensor) -> (Tensor, Tensor) {
  let forward = layer.forward$((Tensor) => Tensor);
  let invoke = layer$((Tensor) => Tensor);
  (forward(x), invoke(x))
}
"#,
  );
  for host in hosts() {
    run_python_client(
      root,
      host,
      "linear",
      ".",
      concat!(
        include_str!("../fixtures/linear_hooks.py"),
        r#"
for weight in (None, torch.tensor([1.0, 3.0])):
  logits = torch.tensor([[0.4, 0.8], [0.7, 0.1]], requires_grad=True)
  target = torch.tensor([0, 1])
  expected = torch.nn.functional.cross_entropy(logits, target, weight=weight)
  actual, saved = linear.loss(logits, target, weight)
  assert saved is weight
  assert torch.equal(actual, expected)
  assert torch.equal(torch.autograd.grad(actual, logits)[0],
    torch.autograd.grad(expected, logits)[0])
"#
      ),
    );
  }
  write(
    root,
    "src/bad.goo",
    "use python::torch::nn::Linear; fn f() { Linear(2, 2).forward(true); }",
  );
  fails(root, &["check"], "expected torch.Tensor, found bool");
  write(
    root,
    "src/bad.goo",
    "use python::torch::nn::Linear; fn f() { Linear(2, 2).train(5); }",
  );
  fails(root, &["check"], "expected bool, found i32");
}

#[test]
fn inferred_inputs_accept_subclasses_but_preserve_goo_class_identity() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "parts.pyi",
    r#"
from base import Parent as Base
class Layer(Base): ...
class Unrelated: ...
class Left(Right): ...
class Right(Left): ...
"#,
  );
  write(
    root,
    "base.pyi",
    "class Parent: ...\ndef add(item: Parent) -> Parent: ...",
  );
  write(
    root,
    "lib.pyi",
    "from parts import Layer\nfrom base import Parent",
  );
  let imports = r#"
use python::{base, lib, parts};
use python::base::Parent;
"#;
  write(
    root,
    "good.goo",
    &format!(
      "{imports}
fn accept(child: lib::Layer, other: lib::Parent) -> Parent {{
  base::add(other);
  base::add(child)
}}
"
    ),
  );
  success(root, &["check", "good.goo"]);
  for code in [
    "fn f() { base::add(parts::Unrelated()); }",
    "fn f() { base::add(parts::Left()); }",
    "fn f(child: lib::Layer) -> Parent { child }",
    "fn f(other: lib::Parent) -> Parent { other }",
    "#[pyi] fn base::add(item: Parent) -> Parent; fn f(child: lib::Layer) { base::add(child); }",
  ] {
    write(root, "bad.goo", &format!("{imports}\n{code}"));
    fails(root, &["check", "bad.goo"], "expected base.Parent");
  }
}

#[test]
fn dynamic_python_arguments_keep_identity_and_class_checks() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "api.pyi",
    r#"
class Value: ...
class Child(Value): ...
def same(x: list[int], y: list[int]) -> bool: ...
def consume(x: Value) -> int: ...
def echo(n: int) -> tuple[int]: ...
"#,
  );
  write(
    root,
    "client.goo",
    r#"
use python::{PyObject, api};
pub fn mutate(x: PyObject) -> bool { api::same(x, x) }
pub fn check(x: api::Child) -> bool { PyObject::attempt(() => api::consume(x)).is_ok() }
pub fn number(n: i32) -> int { api::echo(n).0 }
"#,
  );
  write(
    root,
    "api.py",
    r#"
class Value:
  pass

class Child:
  pass

def same(x, y):
  x.append(3)
  return x is y

def consume(x):
  return 42

def echo(n):
  return (n,)
"#,
  );
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      "client.goo",
      r#"
from pathlib import Path
import sys

sys.path.insert(0, str(Path.cwd()))
import api
import client

values = [1, 2]
assert client.mutate(values)
assert values == [1, 2, 3]
assert not client.check(api.Child())
assert client.number(42) == 42
"#,
    );
  }
}

#[test]
fn separate_stub_packages_report_the_definition_file() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "library.py", "def size(x: str) -> str: ...");
  write(
    root,
    "library-stubs/__init__.pyi",
    "from .detail import measure as size",
  );
  write(
    root,
    "library-stubs/detail.pyi",
    "def measure(x: int, /) -> int: ...",
  );
  let f = |expr: &str| {
    write(
      root,
      "main.goo",
      &format!("use python::library; fn run() -> int {{ library::size({expr}) }}"),
    )
  };
  f("4");
  success(root, &["check", "main.goo"]);
  for input in ["false", "x: 4"] {
    f(input);
    let output = command(root, &["check", "main.goo"]);
    assert!(!output.status.success());
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
      message.contains("signature for `library.size`"),
      "{message}"
    );
    assert!(
      message.contains(root.join("library-stubs/detail.pyi").to_str().unwrap()),
      "{message}"
    );
  }
}

#[test]
fn moving_or_reordering_annotations_preserves_wheel_contents() {
  let mut previous = None;
  for inline in [false, true] {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let config = if inline {
      "[python]\ntype_paths = ['vendor']"
    } else {
      ""
    };
    write(
      root,
      "Goo.toml",
      &format!("[package]\nname = 'inference'\nversion = '1.0.0'\n{config}"),
    );
    write(
      root,
      "src/client.goo",
      r#"
use python::model::{Layer, Tensor, width};
pub fn project(layer: Layer, x: Tensor) -> int { width(layer.forward(x)) + 1n }
"#,
    );
    let mut parts = [
      "class Tensor: ...",
      "class Layer:\n  def forward(self, x: Tensor) -> Tensor: ...",
      "def width(x: Tensor) -> int: ...",
    ];
    let source = if inline {
      "vendor/model.py"
    } else {
      parts.reverse();
      "stubs/model.pyi"
    };
    write(root, source, &parts.join("\n"));
    success(root, &["wheel", "-t", "python", "--out-dir", "out"]);
    let wheel = fs::read_dir(root.join("out"))
      .unwrap()
      .next()
      .unwrap()
      .unwrap()
      .path();
    let bytes = fs::read(wheel).unwrap();
    if let Some(before) = previous.replace(bytes) {
      assert!(previous.as_ref() == Some(&before));
    }
  }
}
