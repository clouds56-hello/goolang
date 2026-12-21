use super::*;

#[path = "python_typed_dict_get.rs"]
mod get;

const GUIDE: &str = include_str!("../../rfcs/0271-python-typed-dicts.md");

#[test]
fn typed_dict_guide() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let program = rfc_sample(GUIDE, "rust");
  write(root, "batches.py", rfc_sample(GUIDE, "python"));
  write(root, "main.goo", program);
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
  write(
    root,
    "bad.goo",
    &program.replace(
      "println(batch",
      "let count: int = batch[\"source\"]; println(batch",
    ),
  );
  fails(root, &["check", "bad.goo"], "expected int, found str");
}

const FIELDS: &str = r#"
from typing_extensions import Required as Must, TypedDict as Record, NotRequired as Maybe
from boxes import Token as Value

class Common(Record, total=False):
  """Required fields and the origin of the diamond."""
  source: 'Must[str]'
  count: int
  value: Value
  tag: Maybe["str"]
  label: str | None

class Left(Common):
  codes: list[int]

class Right(Common):
  pair: tuple[str, Value]

Metadata = Record("Metadata", {"data-id": Must[int], "class": str}, total=False)

class Row(Left, Right):
  meta: Metadata
  previous: Maybe['Row']
  items: int
"#;

const API: &str = r#"
import typing as t
from fields import Common, Row as Batch

def echo(x: Common) -> Common: ...
def accept(x: Common | None) -> Common | None: ...
def checked(x) -> Batch: ...
def rows(xs) -> t.Iterator[Batch]: ...
@t.overload
def pick(x: Common) -> int: ...
@t.overload
def pick(x: str) -> str: ...

class Dataset:
  current: Batch
  def create(self) -> Batch: ...
"#;

fn write_api(root: &Path) {
  write(root, "fields.pyi", FIELDS);
  write(root, "api.pyi", API);
  write(
    root,
    "boxes.py",
    "class Token:\n  def scale(self, n: int) -> int:\n    return 2 * n\n",
  );
  // Neither the stub-only module nor the re-exported TypedDict
  // exists at runtime. Only the values below need importing.
  write(
    root,
    "api.py",
    r#"
def echo(x):
  return x

accept = checked = echo
rows = iter

def pick(x):
  return x["count"]

class Dataset:
  def create(self):
    return self.current
"#,
  );
}

#[test]
fn inherited_and_recursive_fields_keep_live_values_and_errors() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write_api(root);
  write(
    root,
    "client.goo",
    include_str!("../fixtures/typed_dicts.goo"),
  );
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      "client.goo",
      include_str!("../fixtures/typed_dicts.py"),
    );
  }
}

#[test]
fn field_diagnostics_distinguish_absence_from_none_and_unknown_keys() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write_api(root);
  for (expr, message) in [
    (r#"let n: str = b["count"]"#, "expected str, found int"),
    (r#"let n: int = b["tag"]"#, "expected int, found str"),
    (
      r#"let n: str = b["label"]"#,
      "expected str, found str | None",
    ),
    (
      r#"let n: int = b["pair"]"#,
      "expected int, found (str, boxes.Token)",
    ),
    (
      r#"let n: int = b["meta"]["class"]"#,
      "expected int, found str",
    ),
    (
      r#"let n: int = api::checked(b)["value"]"#,
      "expected int, found boxes.Token",
    ),
    (r#"let n: int = b[key]"#, "expected int, found PyObject"),
    (
      r#"let n: int = b["co" + "unt"]"#,
      "expected int, found PyObject",
    ),
    (
      r#"let n: int = b["absent"]"#,
      "expected int, found PyObject",
    ),
    (r#"let n: int = b.count"#, "expected int, found PyObject"),
    (r#"let n: int = b["codes"]"#, "expected int, found PyObject"),
    (r#"let n: int = b[0]"#, "expected int, found PyObject"),
    (
      r#"let n: int = b["count", 0]"#,
      "expected int, found PyObject",
    ),
    (r#"let n: int = b[..]"#, "expected int, found PyObject"),
    (
      "let n: fields::Metadata = b",
      "expected fields.Metadata, found fields.Row",
    ),
    (
      r#"api::echo(b["meta"])"#,
      "expected fields.Common, found fields.Metadata",
    ),
    ("api::accept(false)", "expected None | fields.Common"),
    (
      "x$(api::Batch | fields::Metadata)",
      "unsupported Python type check",
    ),
    (
      "x$(api::Batch | dict<str, int>)",
      "unsupported Python type check",
    ),
    ("x$(api::Batch | Mapping)", "unsupported Python type check"),
  ] {
    write(
      root,
      "bad.goo",
      &format!(
        r#"
use python::{{api, fields, PyObject}};
use python::builtins::dict as Mapping;
fn bad(b: api::Batch, x: PyObject, key: str) {{ {expr}; }}
"#
      ),
    );
    fails(root, &["check", "bad.goo"], message);
  }
}

#[test]
fn uncertain_fields_preserve_dynamic_lookups() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "forms.pyi",
    r#"
import typing as t
class Left(t.TypedDict):
  x: str
  value: int
class Right(t.TypedDict):
  x: int
class Both(Left, Right):
  extra: int
class Duplicate(Left):
  x: str
  y: int
  y: str
class IncludesUnknown(Left, Missing):
  extra: int
class Cycle(t.TypedDict, Other):
  x: int
class Other(Cycle):
  y: int
class Generic(t.TypedDict, t.Generic[T]):
  x: T
  y: int
class Unsupported(t.TypedDict, total=dynamic):
  y: int
class Partial(t.TypedDict, total=True):
  unknown: t.Any
  union: Left | Right
  mixed: Left | dict[str, int]
  mutable: bytearray
  nested: tuple[int, list[int]]
  malformed: "Missing["
  known: int
Fields = {"x": int}
Dynamic = t.TypedDict("Dynamic", Fields)
Wrong = t.TypedDict("Other", {"x": int})
Spread = t.TypedDict("Spread", {**Fields})
Factory = t.TypedDict("Factory", {"x": int, "x": str})

class TypedDict:
  pass
class Ordinary(TypedDict):
  x: int
"#,
  );
  write(
    root,
    "main.goo",
    r#"
use python::{forms as f, PyObject};
fn unknown(
  both: f::Both, dup: f::Duplicate, missing: f::IncludesUnknown, cycle: f::Cycle,
  generic: f::Generic, bad: f::Unsupported, p: f::Partial, other: f::Ordinary,
  factory: f::Factory
) -> [PyObject] {
  [
    both["x"], dup["x"], dup["y"], missing["value"], missing["extra"], cycle["x"],
    generic["y"], bad["y"], p["unknown"], p["union"], p["mixed"], p["mutable"],
    p["nested"], p["malformed"], other["x"], f::Wrong()["x"], f::Dynamic()["x"],
    f::Spread()["x"], factory["x"]
  ]
}
fn known(both: f::Both, p: f::Partial, other: f::Ordinary) -> int {
  both["value"] + both["extra"] + p["known"] + other.x
}
"#,
  );
  success(root, &["check", "main.goo"]);
}

#[test]
fn constructors_imports_and_local_signatures_retain_the_right_type() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname='client'");
  write(
    root,
    "forms.py",
    r#"
from typing import TypedDict as Shape
from pathlib import Path
Path("loaded").touch()

Info = Shape("Info", {"x-id": int, "file": str}, total=False)

class Batch(Shape):
  size: int
  info: Info

class Data:
  def __init__(self):
    self.current = Batch(size=2, info=Info(file="a"))

# Rebinding the factory cannot change the classes already constructed.
Shape = object
"#,
  );
  write(
    root,
    "src/client.goo",
    r#"
use python::forms::{Batch as Row, Info, Data};
use python::{forms, PyObject};
use python::builtins as py;
type Batch = Row;
#[pyi] fn forms::expected() -> Batch;
multi fn kind(x: Batch) -> int { 1n }
multi fn kind(x: Info) -> int { 2n }
multi fn kind(x: PyObject) -> int { 3n }

pub fn make() -> (Batch, Info, int, str) {
  let info = Info(py::dict(file: "train"));
  info["x-id"] = 4;
  let a = Row(size: 3, info: info);
  let b = forms::Batch();
  assert(kind(a) == 1n && kind(b) == 1n && kind(a["info"]) == 2n);
  assert(a["info"] is info);
  (a, info, a["info"]["x-id"] + a["size"], Data().current["info"]["file"].upper())
}
fn declared() -> int { forms::expected()["size"] }
"#,
  );
  write(
    root,
    "src/other.goo",
    r#"
use python::forms::Batch;
use python::builtins::dict as Mapping;
#[pyi] impl Mapping {
  #[protocol(getitem)] fn entry(self, _: str) -> str;
}
pub fn local(b: Batch) -> str { b["size"].upper() }
"#,
  );
  let output = check_without_python(root);
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert!(!root.join("loaded").exists());
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      ".",
      r#"
import sys
sys.path.insert(0, ".")
import client

a, meta, number, file = client.make()
assert type(a) is dict and a["info"] is meta
assert (number, file) == (7, "A")
assert client.local({"size": "ok"}) == "OK"
"#,
    );
  }
  assert!(root.join("loaded").exists());
}

#[test]
fn package_specific_type_paths_apply_at_the_read() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='client'\n[dependencies]\nproducer={path='producer'}",
  );
  write(root, "producer/Goo.toml", "[package]\nname='producer'");
  for (path, ty) in [("producer/api.pyi", "str"), ("api.pyi", "int")] {
    write(
      root,
      path,
      &format!("from typing import TypedDict\nclass Row(TypedDict):\n  field: {ty}\n"),
    );
  }
  write(
    root,
    "producer/src/data.goo",
    r#"
use python::api;
pub type Batch = api::Row;
pub fn read(b: Batch) -> str { b["field"].upper() }
"#,
  );
  write(
    root,
    "src/client.goo",
    r#"
use producer::data::{Batch, read};
pub fn local(b: Batch) -> int { b["field"] + 1n }
pub fn remote(b: Batch) -> str { read(b) }
"#,
  );
  write(
    root,
    "producer/api.py",
    "raise AssertionError('compiler imported dependency')",
  );
  write(root, "api.py", "# Row only exists in the stub.");
  success(root, &["check"]);
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      ".",
      r#"
import sys
sys.path.insert(0, ".")
import client
assert client.remote({"field": "goo"}) == "GOO"
assert client.local({"field": 2}) == 3
"#,
    );
  }
  write(
    root,
    "Goo.toml",
    "[package]\nname='client'\n[dependencies]\nproducer={path='producer'}\n[python]\ntype_paths=[]",
  );
  write(
    root,
    "src/client.goo",
    r#"
use producer::data::{Batch, read};
use python::PyObject;
pub fn local(b: Batch) -> PyObject { b["field"] }
pub fn remote(b: Batch) -> str { read(b) }
"#,
  );
  success(root, &["check"]);
}

#[test]
#[ignore = "requires installed PyTorch with FlexKernelOptions"]
fn torch_attention_options_use_the_installed_typed_dict() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let paths = [torch_type_path()];
  write(
    root,
    "Goo.toml",
    &format!("[package]\nname='client'\n[python]\ntype_paths={paths:?}"),
  );
  let (_, guide) = include_str!("../../docs/python.md")
    .split_once("## Read a Python TypedDict")
    .unwrap();
  let source = rfc_sample(guide, "rust");
  write(root, "src/main.goo", source);
  let check = check_without_python(root);
  assert!(
    check.status.success(),
    "{}",
    String::from_utf8_lossy(&check.stderr)
  );
  for host in hosts() {
    let target = if host == "extension" { "native" } else { host };
    assert_eq!(success(root, &["run", "-t", target]), "64 true\n");
    run_python_client(
      root,
      host,
      "client",
      ".",
      r#"
import sys
sys.path.insert(0, ".")
import client
from torch.nn.attention.flex_attention import FlexKernelOptions

assert client.describe({}) == (64, False)
options = FlexKernelOptions(BLOCK_M=32)
assert client.describe(options) == (32, False)
options["PRESCALE_QK"] = True
assert client.describe(options) == (32, True)
for key, value in [("BLOCK_M", True), ("PRESCALE_QK", 1)]:
  try:
    client.describe({**options, key: value})
  except TypeError as error:
    assert key in str(error)
  else:
    raise AssertionError("stale field type")
"#,
    );
  }
  for (old, new, message) in [
    ("let width =", "let width: str =", "expected str, found int"),
    (
      "let scaled =",
      "let scaled: int =",
      "expected int, found bool",
    ),
  ] {
    write(root, "src/main.goo", &source.replace(old, new));
    fails(root, &["check"], message);
  }
}
