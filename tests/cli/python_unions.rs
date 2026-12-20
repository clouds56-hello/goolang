use super::*;

const GUIDE: &str = include_str!("../../rfcs/0263-python-union-types.md");

#[test]
fn optional_match() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "re.pyi", rfc_sample(GUIDE, "python"));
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
    r#"use python::re; fn f() { re::search("", "").group(); }"#,
  );
  fails(root, &["check", "main.goo"], "re.Match");
}

#[test]
fn python_unions_keep_tags_inside_goo() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "union_api.py",
    include_str!("../fixtures/union_api.py"),
  );
  write(
    root,
    "client.goo",
    include_str!("../fixtures/python_unions.goo"),
  );
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      "client.goo",
      include_str!("../fixtures/python_unions.py"),
    );
  }
}

#[test]
fn class_protocol_is_unique_and_exceptions_escape() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "api.py",
    r#"
checks = []
failure = ValueError("instance protocol failed")

class Meta(type):
  def __instancecheck__(cls, x):
    checks.append(cls.__name__)
    if x == "error":
      raise failure
    return cls.__name__ in x

class A(metaclass=Meta): ...
class B(metaclass=Meta): ...

def get(x) -> A | B | None | int:
  return x
"#,
  );
  write(
    root,
    "client.goo",
    r#"
use python::{api, PyObject};
use python::api::{A, B};

type Either = A | B | None | int;
pub fn get(x: PyObject) -> Either { api::get(x) }
pub fn echo(x: Either) -> Either { x }
pub fn callback() -> PyObject { PyObject::callback(echo) }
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
import api
import client

for f in (client.get, client.echo, client.callback()):
  for item in (None, 1):
    api.checks.clear()
    assert f(item) == item
    assert api.checks == []
  for item in (["A"], ["B"]):
    api.checks.clear()
    assert f(item) is item
    assert api.checks == ["A", "B"], api.checks
  for item in ([], ["A", "B"]):
    api.checks.clear()
    try:
      f(item)
    except TypeError as error:
      assert "ambiguous" in str(error) if item else "api.A" in str(error)
    else:
      raise AssertionError("no unique match")
    assert api.checks == ["A", "B"], api.checks
  api.checks.clear()
  try:
    f("error")
  except ValueError as error:
    assert error is api.failure
  else:
    raise AssertionError("lost exception")
  assert api.checks == ["A"]
"#,
    );
  }
}

#[test]
fn unsupported_arms_keep_an_annotation_dynamic_but_explicit_checks_fail() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "api.pyi",
    r#"
import typing as t
from typing_extensions import Optional as Maybe
from typing import Union as Either

def missing() -> int | Unknown: ...
def dynamic() -> t.Optional[t.Any]: ...
def same_kind() -> list[int] | list[str]: ...
def nested() -> list[t.Union[tuple[str, int], tuple[int, int]]]: ...
def narrow(x: "int | str") -> Maybe[int]: ...
def flattened() -> Either[str, int | str, None, t.Optional[int]]: ...

class Model:
  x: str | None
  values: list[int] | None
"#,
  );
  write(
    root,
    "main.goo",
    r#"
use python::{PyObject, api};
fn unknown(m: api::Model) -> [PyObject] {
  [api::missing(), api::dynamic(), api::same_kind(), api::nested(), m.values]
}
fn known(m: api::Model, input: int | str) -> (str | None, int | str | None, None | int) {
  (m.x, api::flattened(), api::narrow(input))
}
"#,
  );
  success(root, &["check", "main.goo"]);
  for ty in [
    "int | i32",
    "PyObject | None",
    "[int] | [str]",
    "[(str, str) | (int, int)]",
  ] {
    write(
      root,
      "main.goo",
      &format!("use python::PyObject; fn bad(x: PyObject) {{ x$({ty}); }}"),
    );
    fails(
      root,
      &["check", "main.goo"],
      "unsupported Python type check",
    );
  }
  for argument in ["true", "None", "x"] {
    write(
      root,
      "main.goo",
      &format!("use python::api; fn bad(x: int | bool) {{ api::narrow({argument}); }}"),
    );
    fails(root, &["check", "main.goo"], "expected str | int");
  }
}
