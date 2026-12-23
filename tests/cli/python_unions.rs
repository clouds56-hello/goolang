use super::*;

const GUIDE: &str = include_str!("../../rfcs/0263-python-union-types.md");

#[test]
fn transparent_python_checks_reject_indistinguishable_payloads() {
  for variants in [
    "Small(i32), Big(int)",
    "Items([str]), Scores([int])",
    "Text(str), Other(PyObject)",
    "Leaf(int), Branch([Choice])",
  ] {
    let source = format!(
      "use python::PyObject; #[transparent] enum Choice {{ {variants} }}\nfn read(x: PyObject) -> Choice {{ x$Choice }}"
    );
    let package = goolang::Package::single(source);
    let error = package.check().expect_err(variants);
    assert!(
      error.message.contains("unsupported Python type check"),
      "{}",
      package.render(&error)
    );
  }
}

#[test]
fn transparent_enums_cross_python_as_plain_payloads() {
  let source = r#"
use python::{PyObject, copy};
use python::pathlib::{PurePosixPath, PureWindowsPath};

#[transparent]
enum Atom { Number(int), Name(str) }
#[transparent]
enum Path { Windows(PureWindowsPath), Posix(PurePosixPath) }
#[transparent]
enum Token { Missing, Name(str) }
#[transparent]
enum Id<T> { Value(T) }

#[pyi]
fn copy::copy(value: Atom?) -> Atom?;
pub fn bound(x: Atom?) -> Atom? = copy::copy;
pub fn declared(x: Atom?) -> Atom? { copy::copy(x) }
pub fn identity(x: Atom?) -> Atom? { x }
pub fn unboxed(x: Id<Id<int>>) -> Id<Id<int>> { x }
pub fn check(x: PyObject) -> Atom? { x$(Atom?) }
pub fn flat(x: PyObject) -> str | int | None { x$(str | int | None) }
pub fn nested(x: [Atom?]) -> [Atom?] { x }
pub fn token(x: Token) -> Token { x }
pub fn classify(x: Atom?) -> str {
  if x is None { return "missing"; }
  match x { Atom::Number(n) => str(n + 1n), Atom::Name(s) => s.upper() }
}
pub fn path(x: Path?) -> Path? { x }
pub fn path_check(x: PyObject) -> Path? { x$(Path?) }
pub fn callback() -> PyObject { PyObject::callback(identity) }
pub fn call(f: PyObject, x: Atom?) -> Atom? { f(x)$(Atom?) }
pub fn saved(f: (Atom?) => Atom?, x: Atom?) -> Atom? { f(x) }
"#;
  let script = r#"
import sys
from pathlib import PurePosixPath, PureWindowsPath
sys.path.insert(0, ".")
import client

callback = client.callback()
for x in [None, "", 0, "text", 2 ** 70]:
  for f in [client.bound, client.declared, client.identity, client.flat, client.check, callback]:
    y = f(x)
    assert type(y) is type(x) and y == x, (f, x, y)
  assert client.call(lambda value: value, x) == x
  assert client.saved(lambda value: value, x) == x
assert client.nested(["hi", 0, None]) == ["hi", 0, None]
assert [client.classify(x) for x in [None, 7, "hi"]] == ["missing", "8", "HI"]
assert client.token(None) is None and client.token("test") == "test"
assert client.unboxed(17) == 17
for x in [None, PurePosixPath("/tmp"), PureWindowsPath("C:/tmp")]:
  assert client.path(x) is x and client.path_check(x) is x
for f in [client.identity, client.check, client.declared, client.bound, callback]:
  for value in [False, (0, "x"), b"x"]:
    try:
      f(value)
    except TypeError:
      pass
    else:
      raise AssertionError((f, value))
"#;
  for host in hosts() {
    python_client(host, "client", source, script);
  }
}

#[test]
fn nullable_objects_use_python_identity_at_every_boundary() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "client.goo",
    r#"
use python::{PyObject, builtins};
use python::pathlib::PurePosixPath;
fn wrap<T>(value: T) -> T? { value }
fn hosted(n: int?) -> Option<int> = builtins::abs;
pub fn present(value: PyObject?) -> bool { value.is_some() }
pub fn raw(value: PyObject) -> bool { value.is_some() }
pub fn absent(value) -> bool { value.is_none() }
pub fn prelude(value) -> bool { is_none(value) }
pub fn qualified(value) -> bool { value.std::core::is_some() }
pub fn once(f) -> bool { f().is_none() }
pub fn member(value: PurePosixPath) -> PyObject { value.is_none() }
pub fn attribute(value) {
  let check = value.is_none;
  check()
}
pub fn indirect(value) -> bool {
  let check: (PyObject) => bool = is_none;
  check(value)
}
pub fn direct(value: PyObject) -> bool { Some(value).is_some() }
pub fn generic(value: PyObject) -> bool { wrap(value).is_some() }
pub fn checked(value: PyObject) -> bool { (value$(PyObject | None)).is_some() }
pub fn identity(value: Option<PyObject>) -> PyObject? { value }
pub fn stored(value: PyObject) -> bool { [value].first().is_some() }
pub fn absolute(value: int) -> int? { hosted(value) }
pub fn callback() -> PyObject { PyObject::callback(identity) }
pub fn nested(value: [int?]) -> [Option<int>] { value }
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
from pathlib import PurePosixPath
sys.path.insert(0, ".")
import client

class Guard:
  def __eq__(self, other):
    raise AssertionError("called equality")
  def __bool__(self):
    raise AssertionError("called truth conversion")
  def __getattr__(self, name):
    raise AssertionError("looked up " + name)

class Custom(PurePosixPath):
  def is_none(self):
    return "method"

assert client.member(Custom("file")) == "method"
assert client.attribute(Custom("file")) == "method"
callback = client.callback()
for item in (None, False, 0, "", [], Guard()):
  for test in (client.present, client.direct, client.generic, client.checked, client.stored):
    assert test(item) is (item is not None), test
  for test in (client.raw, client.qualified):
    assert test(item) is (item is not None), test
  for test in (client.absent, client.prelude, client.indirect):
    assert test(item) is (item is None), test
  assert client.identity(item) is item
  assert callback(item) is item
items = iter([None, False])
assert client.once(lambda: next(items)) is True
assert client.once(lambda: next(items)) is False
assert client.absolute(-4) == 4
assert client.nested([0, None, 4]) == [0, None, 4]
try:
  client.nested([(1, None)])
except TypeError:
  pass
else:
  raise AssertionError("accepted a tagged tuple as a nullable integer")
"#,
    );
  }
}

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
use python::{PyList, PyObject, api};
fn unknown(m: api::Model) -> [PyObject] {
  [api::missing(), api::dynamic(), api::same_kind(), api::nested()]
}
fn optional_values(m: api::Model) -> PyList<int>? { m.values }
fn known(m: api::Model, input: int | str) -> (str | None, int | str | None, None | int) {
  (m.x, api::flattened(), api::narrow(input))
}
"#,
  );
  success(root, &["check", "main.goo"]);
  for ty in [
    "int | i32",
    "PyObject | str",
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

#[test]
fn optional_classes_recheck_dynamic_inputs_and_stale_subclasses() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "api.pyi",
    r#"
class Base: ...
class Child(Base): ...
def accept(x: Base | None) -> bool: ...
def update(x: Base | list[int], y) -> bool: ...
"#,
  );
  write(
    root,
    "api.py",
    r#"
class Base: ...
class Child: ...

seen = []
def accept(x):
  seen.append(x)
  return True

def update(x, y):
  x.append(3)
  return x is y
"#,
  );
  write(root, "barrel.pyi", "from api import Base as Item");
  write(root, "barrel.py", "class Item: ...");
  write(
    root,
    "client.goo",
    r#"
use python::{api, PyObject};
use python::api::Child;
use python::barrel::Item;
pub fn alias(x: Item) -> bool { PyObject::attempt(() => api::accept(x)).is_ok() }
pub fn aliases(x: Item | Child | None) -> bool { PyObject::attempt(() => api::accept(x)).is_ok() }
pub fn direct(x: Child) -> bool { PyObject::attempt(() => api::accept(x)).is_ok() }
pub fn optional(x: Child | None) -> bool { PyObject::attempt(() => api::accept(x)).is_ok() }
pub fn dynamic(x: PyObject) -> bool { PyObject::attempt(() => api::accept(x)).is_ok() }
pub fn mutate(x: PyObject) -> bool { api::update(x, x) }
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
import barrel
import client
x = api.Child()
alias = barrel.Item()
assert not client.alias(alias)
assert not client.aliases(alias)
assert not client.aliases(x)
assert not client.direct(x)
assert not client.optional(x)
assert not client.dynamic(x)
assert not client.dynamic(1)
assert api.seen == []
item = api.Base()
assert client.optional(None) and client.dynamic(item) and client.dynamic(None)
assert api.seen == [None, item, None]
values = [1]
assert client.mutate(values)
assert values == [1, 3]
"#,
    );
  }
}

#[test]
fn overload_results_need_coverage_of_the_argument_unions() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "api.pyi",
    r#"
from typing import overload
@overload
def single(x: int) -> str: ...
@overload
def single(x: str) -> str: ...
@overload
def pair(x: int, y: int) -> int: ...
@overload
def pair(x: str, y: str) -> int: ...
@overload
def full(x: int, y: str | int) -> int: ...
@overload
def full(x: str, y: int | str) -> int: ...
@overload
def by_second(x, y: int) -> int: ...
@overload
def by_second(x: int, y: str) -> int: ...
@overload
def homogeneous(xs: list[int]) -> str: ...
@overload
def homogeneous(xs: list[str]) -> str: ...
@overload
def overlap(xs: list[int]) -> int: ...
@overload
def overlap(xs: list[int | str]) -> str: ...
@overload
def wide(
  a: int | str, b: int | str, c: int | str, d: int | str,
  e: int | str, f: int | str, g: int | str = ...
) -> str: ...
@overload
def wide(a: bool) -> bool: ...
"#,
  );
  write(
    root,
    "main.goo",
    r#"
use python::{api, PyObject};
fn report(x: int | str, y: int | str, z: bool | int) -> (str, int, PyObject, PyObject) {
  (api::single(x), api::full(x, y: y), api::pair(x, y: y), api::single(z))
}
fn untyped(x: int | str, y: int | str) -> PyObject { api::by_second(x, y) }
fn mixed(xs: [int | str]) -> (PyObject, PyObject) {
  (api::homogeneous(xs), api::overlap(xs))
}
fn bounded(x: int | str) -> (str, PyObject) {
  (api::wide(x, x, x, x, x, x), api::wide(x, x, x, x, x, x, x))
}
"#,
  );
  success(root, &["check", "main.goo"]);
}
