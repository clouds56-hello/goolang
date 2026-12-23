use super::*;

const GUIDE: &str = include_str!("../../rfcs/0273-python-iterable-items.md");

#[test]
fn iterable_guide_restarts_a_list_and_resumes_a_cursor() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let source = rfc_sample(GUIDE, "rust");
  write(root, "main.goo", source);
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
    &source.replace("visit(rows);", "let cursor: Iterator<int> = rows;"),
  );
  fails(
    root,
    &["check", "bad.goo"],
    "expected collections.abc.Iterator<int>, found collections.abc.Iterable<int>",
  );
}

#[test]
fn annotations_preserve_python_iterable_identity_and_laziness() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "iterable_api.py",
    include_str!("../fixtures/iterable_api.py"),
  );
  write(root, "Goo.toml", "[package]\nname='client'");
  write(
    root,
    "src/main.goo",
    include_str!("../fixtures/iterables.goo"),
  );
  let output = check_without_python(root);
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  for host in hosts() {
    run_python_client(
      root,
      host,
      "client",
      ".",
      include_str!("../fixtures/iterables.py"),
    );
  }
}

#[test]
fn iterable_diagnostics_keep_the_iterator_contract_and_check_known_items() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "iterable_api.py",
    include_str!("../fixtures/iterable_api.py"),
  );
  for (source, diagnostic) in [
    ("type Bad = Iterable<int, str>;", "expects 1 type arguments"),
    (
      "type Bad = Iterable<[int]>;",
      "unsupported Python iterable item type",
    ),
    (
      "type Groups<T> = Iterable<(str, T)>; type Bad = Groups<bytearray>;",
      "unsupported Python iterable item type",
    ),
    (
      "type Bad = Iterable<Iterable<int> | Iterable<str>>;",
      "unsupported Python iterable item type",
    ),
    (
      "use python::unknown::Iterable as Other; type Bad = Other<int>;",
      "expects 0 type arguments",
    ),
    (
      "#[pyi] impl Stream { #[protocol(iter)] fn bad(self) -> Iterable<int>; }",
      "must return `Iterator<T>`",
    ),
    (
      "fn bad(xs: Iterable<int>) -> Iterable<str> { xs }",
      "expected collections.abc.Iterable<str>, found collections.abc.Iterable<int>",
    ),
    (
      "fn bad(xs: Iterator<int>) -> Iterable<str> { xs }",
      "expected collections.abc.Iterable<str>, found collections.abc.Iterator<int>",
    ),
    (
      "fn bad(xs: Iterable<int>) { for x in xs { let _: str = x; } }",
      "expected str, found int",
    ),
    (
      "fn bad(xs: Iterable<int>) -> [str] { [x for x in xs] }",
      "expected str, found int",
    ),
    (
      "fn bad() { api::echo(123); }",
      "expected collections.abc.Iterable<int>",
    ),
    (
      "fn bad() { api::echo([true]); }",
      "expected collections.abc.Iterable<int>",
    ),
    (
      "fn bad() { api::echo((2, true)); }",
      "expected collections.abc.Iterable<int>",
    ),
    (
      "fn bad() { api::total({\"a\": 3}); }",
      "collections.abc.Iterable<int>",
    ),
    (
      "fn bad(xs: Iterator<str>) { api::echo(xs); }",
      "expected collections.abc.Iterable<int>",
    ),
    (
      "fn bad(xs: Iterable<str>) { api::echo(xs); }",
      "expected collections.abc.Iterable<int>",
    ),
    (
      "fn bad() { api::combined([[false]], {\"key\": [\"ok\"]}); }",
      "expected PyList<collections.abc.Iterable<int>>",
    ),
  ] {
    write(
      root,
      "bad.goo",
      &format!(
        "use python::typing::{{Iterable, Iterator}}; use python::iterable_api as api; use python::iterable_api::Stream; {source}"
      ),
    );
    fails(root, &["check", "bad.goo"], diagnostic);
  }
}

#[test]
fn stubbed_and_explicit_iterables_keep_forwarding_lazy() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "producer.pyi",
    r#"
from typing import Iterable as Items
from collections.abc import Iterable

class Box:
  values: Items[int]

class Hidden: ...
def fetch(box: Box) -> "Iterable[int]": ...
def optional(box: Box) -> Items[str] | None: ...
def keep(values: Iterable[Hidden]) -> Items[Hidden]: ...
def convert(values: Items[str]) -> list[str]: ...
"#,
  );
  write(
    root,
    "producer.py",
    r#"
class Box:
  def __init__(self, values):
    self.values = values

  def read(self):
    return self.values

def fetch(box):
  return box.values

def optional(box):
  return box.values

def keep(values):
  return values

def convert(values):
  return list(values)
"#,
  );
  write(
    root,
    "client.goo",
    r#"
use python::{producer, PyObject};
use python::producer::Box;
use python::collections::abc::Iterable;

type Numbers = Iterable<int>;
#[pyi] impl Box { fn read(self) -> Numbers; }

pub fn values(b: Box) -> [int] {
  [n + 1n for n in b.values] + [n + 2n for n in producer::fetch(b)] +
    [n + 3n for n in b.read()]
}
pub fn optional(b: Box) -> [str] {
  let ns = producer::optional(b);
  if ns is None { return []; };
  [name.upper() for name in ns]
}
pub fn keep(xs: Iterable<producer::Hidden>) -> PyObject { producer::keep(xs) }
pub fn chars() -> [str] { producer::convert("abc")$[str] }
pub fn plain(xs: Numbers) -> Iterable { xs }
pub fn update(xs: Iterable<PyObject>) -> PyObject {
  for row in xs {
    row[0] = 9;
    return row;
  }
  xs
}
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
sys.path.insert(0, ".")
import client
from producer import Box

items = iter([[1]])
assert client.keep(items) is items
assert client.plain(items) is items
row = next(items)
assert client.update([row]) is row and row == [9]
assert client.values(Box([2, 4])) == [3, 5, 4, 6, 5, 7]
assert client.values(Box(iter([2, 4]))) == [3, 5]
assert client.optional(Box(None)) == []
assert client.optional(Box(["x", "yz"])) == ["X", "YZ"]
assert client.chars() == ["a", "b", "c"]
"#,
    );
  }
}

#[test]
fn iterable_guide_accepts_lists_and_generators_from_python() {
  let (_, example) = include_str!("../../docs/python.md")
    .split_once("### Accept a Python iterable")
    .unwrap();
  let script = format!(
    "import sys\nsys.path.insert(0, '.')\n{}",
    rfc_sample(example, "python")
  );
  for host in hosts() {
    python_client(host, "client", rfc_sample(example, "rust"), &script);
  }
}
