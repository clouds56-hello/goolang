use super::*;

const GUIDE: &str = include_str!("../../rfcs/0262-python-overloads.md");

#[test]
fn operator_overloads() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "operator.pyi", rfc_sample(GUIDE, "python"));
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
    r#"use python::operator::add; fn f() { let x: int = add("a", "b"); }"#,
  );
  fails(root, &["check", "main.goo"], "expected int, found str");
}

const API: &str = r#"
from typing import overload as case, Self, Any
import typing as t

events = []

@case
def pick(n: int, /, *, step: int = ...) -> int: ...
@t.overload
def pick(n: str, /, *, end: str = ...) -> str: ...
def pick(n, **kwargs) -> Any:
  events.append("pick")
  return n + kwargs.get("step", kwargs.get("end", 1 if isinstance(n, int) else "!"))

@case
def report(n: str) -> str: ...
@case
def report(n: int) -> str: ...
def report(n):
  return str(n)

class Parent:
  @case
  def __init__(self, n: int) -> None: ...
  @case
  def __init__(self, n: str) -> None: ...
  def __init__(self, n):
    self.n: int = int(n)

  @case
  def adapt(self, target: "Parent") -> Self: ...
  @case
  def adapt(self, target: int) -> int: ...
  def adapt(self, target):
    if isinstance(target, Parent):
      return self
    return self.n + target

  @case
  def __call__(self, text: str, /) -> str: ...
  @case
  def __call__(self, *, step: int = ...) -> int: ...
  def __call__(self, text=None, *, step=0):
    if text is None:
      return self.n + step
    return text * self.n

class Layer(Parent):
  pass
"#;

#[test]
fn implementation_is_live_and_type_evidence_preserves_evaluation_order() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "pkg/api.py", API);
  write(
    root,
    "pkg/__init__.py",
    "from .api import Layer as Model, pick, report",
  );
  write(
    root,
    "client.goo",
    r#"
use python::pkg::{Model, pick, report};
use python::PyObject;

// A list preserves the inferred item type for this assertion.
multi fn inferred(_: [PyObject]) -> str { "unknown" }
multi fn inferred(_: [Model]) -> str { "model" }
multi fn inferred(_: [int]) -> str { "int" }
multi fn inferred(_: [str]) -> str { "str" }

pub fn infer(m: Model, fetch: PyObject) -> (str, int, str, int) {
  let a = pick(fetch("first")$int, step: fetch("second")$int);
  let changed = m.adapt(Model("3"));
  assert(inferred([changed]) == "model" && changed is m);
  assert(inferred([pick("a")]) == "str");
  assert(inferred([m.adapt(1)]) == "int");
  assert(inferred([m()]) == "int");
  let forward = changed.adapt(Model(2));
  (forward(pick("b", end: "?")).upper(), a + forward(step: 3), pick("x").upper(), m.n + m.adapt(2))
}

pub fn dynamic(x: PyObject, args: PyObject) -> (str, str, str, str, str, int) {
  (
    inferred([pick(x)]), inferred([report(x)]), inferred([pick(*args)]),
    report(*args).upper(), inferred([pick(false)]), pick(x, step: 3) + 1n
  )
}

pub fn recover(m: Model) -> bool { PyObject::attempt(() => m.adapt(2)).is_ok() }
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
from pkg import Model
from pkg.api import events
import client

def fetch(label):
  events.append(label)
  return 2 if label == "first" else 4

m = Model(2)
assert client.infer(m, fetch) == ("B?B?", 11, "X!", 6)
assert events == ["first", "second", "pick", "pick", "pick", "pick"], events
assert client.dynamic(5, ["abc"]) == ("unknown", "str", "unknown", "ABC", "unknown", 9)
assert client.recover(m)
m.adapt = lambda value: "wrong result"
assert not client.recover(m)
"#,
    );
  }
}

#[test]
fn ambiguity_partial_signatures_and_file_local_priority() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "api.pyi",
    r#"
from typing_extensions import overload as choice
from typing import Any

@choice
def conflict(x: int) -> int: ...
@choice
def conflict(x: int) -> str: ...
@choice
def partial(x: int) -> int: ...
@choice
def partial(x: Unknown) -> str: ...
@choice
def variadic(*x: str) -> str: ...
@choice
def variadic(x: int) -> int: ...
@choice
def by_name(x: Any, /, *, mode: int) -> str: ...
@choice
def by_name(x: Any, /, *, count: str = ...) -> int: ...
@choice
def subset(x: int) -> str: ...
@choice
def subset(x: str) -> str: ...
@choice
def subset(x: bool, y: bool) -> bool: ...
@choice
def malformed(x: int) -> int: ...
@choice
def malformed(x: str) -> str: ...
def malformed(x: bool) -> bool: ...
@choice
def one(x: int) -> int: ...
@choice
def local(x: int) -> int: ...
@choice
def local(x: str) -> str: ...
@choice
def items(x: list[int]) -> int: ...
@choice
def items(x: list[str]) -> str: ...
"#,
  );
  write(
    root,
    "broken.py",
    r#"
from typing import overload

@overload
def missing(a: str) -> str: ...
@overload
def missing(a: int) -> int: ...

@overload
def decorated(a: str) -> str: ...
@overload
def decorated(a: int) -> int: ...
@wrapped
def decorated(a): ...
"#,
  );
  write(
    root,
    "main.goo",
    r#"
use python::{api, PyObject, broken};
#[pyi]
fn api::local(key: int) -> bool;

fn uncertain(x: PyObject) -> [PyObject] {
  [
    api::conflict(1), api::partial(1), api::variadic(1), api::one(1),
    api::malformed("x"), api::by_name(x: x), api::by_name(x, count: 8),
    api::subset(true, true, true), api::subset(*x), api::items([]$[int], true),
    broken::missing(1), broken::decorated(2)
  ]
}
fn known(x: PyObject) -> (str, int, str, bool, int, str) {
  (
    api::by_name(x, mode: 2), api::by_name(x), api::subset(x), api::local(key: 1),
    api::items([1n, 2n]), api::items(["a"])
  )
}
"#,
  );
  success(root, &["check", "main.goo"]);
}

#[test]
fn too_many_alternatives_do_not_truncate_to_a_false_match() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let mut stub = String::from("from typing import overload\n");
  stub.push_str(&"@overload\ndef f(n: int) -> int: ...\n".repeat(64));
  stub.push_str("@overload\ndef f(n: int) -> str: ...\n");
  write(root, "api.pyi", &stub);
  write(
    root,
    "main.goo",
    "use python::{api, PyObject}; fn too_large() -> PyObject { api::f(1) }",
  );
  success(root, &["check", "main.goo"]);
}
