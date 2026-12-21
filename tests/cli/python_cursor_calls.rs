use super::*;

const GUIDE: &str = include_str!("../../rfcs/0274-python-cursor-calls.md");

#[test]
fn cursor_guide_checks_the_default_and_reuses_the_same_iterator() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let program = rfc_sample(GUIDE, "rust");
  write(root, "main.goo", program);
  for host in hosts() {
    let target = if host == "extension" { "native" } else { host };
    assert_eq!(
      success(root, &["run", "-t", target, "main.goo"]),
      rfc_sample(GUIDE, "text")
    );
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
  for (old, new, diagnostic) in [
    (
      "let head =",
      "let head: int =",
      "expected int, found int | None",
    ),
    (
      "let cursor =",
      "let cursor: str =",
      "expected str, found collections.abc.Iterator<int>",
    ),
    (
      "println(head + 1n);",
      "let label: str = py::next(cursor);",
      "expected str, found int",
    ),
    (
      "println(head + 1n);",
      "let label: str = py::next(cursor, -1);",
      "expected str, found int",
    ),
  ] {
    write(root, "bad.goo", &program.replace(old, new));
    fails(root, &["check", "bad.goo"], diagnostic);
  }
}

#[test]
fn direct_imports_keep_item_types_and_preserve_python_consumption() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname='client'");
  write(
    root,
    "iterator_api.py",
    include_str!("../fixtures/iterator_api.py"),
  );
  write(
    root,
    "iterable_api.py",
    include_str!("../fixtures/iterable_api.py"),
  );
  write(
    root,
    "src/main.goo",
    include_str!("../fixtures/cursor_calls.goo"),
  );
  write(
    root,
    "src/local.goo",
    r#"
use python::builtins as py;
use python::typing::Iterator;
#[pyi] fn py::next(_: Iterator<int>) -> str;
pub fn local(xs: Iterator<int>) -> str { py::next(xs).upper() }
"#,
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
      include_str!("../fixtures/cursor_calls.py"),
    );
  }
}

#[test]
fn split_first_keeps_the_original_python_cursor() {
  let (_, example) = include_str!("../../docs/python.md")
    .split_once("### Read one item with iter and next")
    .unwrap();
  let script = format!(
    "import sys\nsys.path.insert(0, '.')\n{}",
    rfc_sample(example, "python")
  );
  for host in hosts() {
    python_client(host, "client", rfc_sample(example, "rust"), &script);
  }
}

#[test]
fn discovered_signatures_and_unrelated_imports_keep_their_own_results() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "builtins.pyi",
    r#"
from typing import Iterator

def next(it) -> str: ...
def iter(rows) -> Iterator[str]: ...
"#,
  );
  write(root, "unrelated.py", "def next(items):\n  return items\n");
  write(
    root,
    "client.goo",
    r#"
use python::builtins::{iter as stream, next as read};
use python::typing::{Iterable, Iterator};
use python::unrelated;
use python::PyObject;

pub fn step(xs: Iterator<int>) -> str { read(xs).upper() }
pub fn rows(xs: Iterable<int>) -> [str] { [x.upper() for x in stream(xs)] }
pub fn other(xs: Iterator<int>) -> PyObject { unrelated::next(xs) }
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

xs = iter(["hello", "there"])
assert client.other(xs) is xs
assert client.step(xs) == "HELLO"
assert client.rows(xs) == ["THERE"]
"#,
    );
  }
}
