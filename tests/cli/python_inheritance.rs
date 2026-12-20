use super::*;

const GUIDE: &str = include_str!("../../rfcs/0260-python-inherited-methods.md");

#[test]
fn inherited_path_methods() {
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
    "use python::pathlib::Path; fn f(p: Path) { p.with_suffix(false); }",
  );
  fails(root, &["check", "main.goo"], "expected str, found bool");
}

fn hierarchy(root: &Path) {
  write(
    root,
    "model/__init__.py",
    "from .layers import Child as Layer",
  );
  write(
    root,
    "model/base.py",
    r#"
from typing import Self as Receiver

class Shared(object):
  def __init__(self, n: int, /, *, bias: bool = True) -> None:
    self.n = n + bias

  def __call__(self, scale: int) -> int:
    return self.n * scale

  def copy(self) -> "Receiver":
    return self

  def batch(self, other: Receiver) -> list[Receiver]:
    return [self, other]

  def parent(self) -> "Shared":
    return Shared(1)

  def read(self) -> int:
    return self.n
"#,
  );
  write(
    root,
    "model/layers.py",
    r#"
from .base import Shared as Parent
from . import base as b

class Left(Parent):
  pass

class Right(b.Shared):
  def read(self) -> str:
    return str(self.n)

class Child(Left, Right):
  pass
"#,
  );
}

#[test]
fn aliases_diamond_constructors_and_live_dispatch() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  hierarchy(root);
  write(
    root,
    "client.goo",
    r#"
use python::model::Layer as Model;
use python::model::base::Shared;
use python::PyObject;

multi fn describe(m: Model) -> str { "child" }
multi fn describe(m: Shared) -> str { "parent" }
multi fn describe(m: PyObject) -> str { "unknown" }

pub fn run(x: Model) -> (str, str, int, str) {
  let group = x.batch(Model(3, bias: false));
  assert(group[0] is x);
  let next = group[1].copy();
  (describe(next), describe(x.parent()), next(4) + 1n, x.read().upper())
}

pub fn checked(x: Model) -> bool { PyObject::attempt(() => x.copy()).is_ok() }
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
import model
from model.base import Shared
import client

class Override(model.Layer):
  def read(self):
    return "python"

x = model.Layer(7)
assert client.run(x) == ("child", "parent", 13, "8")
assert client.run(Override(1))[-1] == "PYTHON"
assert client.checked(x)
x.copy = lambda: Shared(2)
assert not client.checked(x)
"#,
    );
  }
}

#[test]
fn inherited_inputs_and_file_local_signatures() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  hierarchy(root);
  for (expression, message) in [
    ("Layer()", "missing argument 1"),
    ("Layer(2, true)", "too many positional arguments"),
    ("Layer(3, bias: 4)", "expected bool"),
    ("Layer(1)(false)", "expected int"),
    ("Layer(1).batch(Shared(2))", "expected model.Layer"),
    ("Layer(1).copy(false)", "too many positional arguments"),
  ] {
    write(
      root,
      "main.goo",
      &format!(
        "use python::model::Layer; use python::model::base::Shared; fn bad() {{ {expression}; }}"
      ),
    );
    let output = command(root, &["check", "main.goo"]);
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(
      !output.status.success() && err.contains(message) && err.contains("base.py"),
      "{err}"
    );
  }
  write(
    root,
    "main.goo",
    r#"
use python::model::Layer;
fn example(x: Layer) -> int { x.copy(1) }
#[pyi] impl Layer { fn copy(self, id: int) -> int; }
"#,
  );
  success(root, &["check", "main.goo"]);
}

#[test]
fn unresolved_and_shadowed_members_remain_dynamic() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "model.py",
    r#"
import typing_extensions as te
class Base:
  def clone(self) -> "te.Self": ...
  def read(self) -> int: ...
class Left(Base): ...
class Right(Base): ...
class A(Left, Right): ...
class B(Right, Left): ...
class Inconsistent(A, B): ...
class Duplicate(Base, Base): ...
class Generic(Base[int]): ...
class First(Second): ...
class Second(First, Base): ...
class Dynamic(Base, missing.Parent):
  def own(self) -> int: ...
class Untyped(Base):
  def read(self, x): ...
class Property(Base):
  @property
  def read(self): ...
class Value(Base):
  read = None
class Annotated(Base):
  read: object
class Custom(Base, metaclass=Meta): ...
"#,
  );
  write(
    root,
    "main.goo",
    r#"
use python::{model, PyObject};
fn known() -> int { model::Dynamic().own() }
fn left() -> model::Left { model::Left().clone() }
fn all_unknown() -> [PyObject] {
  [
    model::Inconsistent().read(1), model::Duplicate().read(1),
    model::First().read(1), model::Dynamic().read(1),
    model::Untyped().read(1), model::Property().read(1),
    model::Value().read(1), model::Annotated().read(1),
    model::Custom().read(1), model::Generic().read(1)
  ]
}
"#,
  );
  success(root, &["check", "main.goo"]);
}

#[test]
fn deep_hierarchy_fallback_does_not_hide_a_shallower_lookup() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let mut stub = String::from("class C0:\n  def read(self) -> int: ...\n");
  for i in 1..=70 {
    stub.push_str(&format!("class C{i}(C{}): ...\n", i - 1));
  }
  write(root, "lib.pyi", &stub);
  write(
    root,
    "main.goo",
    r#"
use python::{lib, PyObject};
fn at_limit() -> (PyObject, int) {
  (lib::C70().read(1), lib::C5().read())
}
"#,
  );
  success(root, &["check", "main.goo"]);
}
