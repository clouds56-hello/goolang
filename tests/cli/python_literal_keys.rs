use super::*;

const GUIDE: &str = include_str!("../../rfcs/0281-python-literal-key-signatures.md");

#[test]
fn literal_key_guide() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let program = rfc_sample(GUIDE, "rust");
  let (_, docs) = include_str!("../../docs/python.md")
    .split_once("## Declare Python keys in Goo")
    .unwrap();
  for source in [program, rfc_sample(docs, "rust")] {
    write(root, "main.goo", source);
    for host in hosts() {
      let target = if host == "extension" { "native" } else { host };
      assert_eq!(
        success(root, &["run", "-t", target, "main.goo"]),
        rfc_sample(GUIDE, "text")
      );
    }
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
  write(
    root,
    "bad.goo",
    &program.replace("let loss =", "let loss: int ="),
  );
  fails(root, &["check", "bad.goo"], "expected int, found float");
}

#[test]
fn literal_keys_are_live_and_check_each_result() {
  for host in hosts() {
    python_client(
      host,
      "literal_keys",
      include_str!("../fixtures/literal_keys.goo"),
      include_str!("../fixtures/literal_keys.py"),
    );
  }
}

#[test]
fn key_signatures_use_decoded_strings_and_live_types() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for owner in ["impl Table", "type View: Table"] {
    for (member, error) in [
      (r#""n": int; "\x6e": bool;"#, r#"duplicate Python key "n""#),
      (r#""list": [int];"#, "unsupported Python key type"),
      (
        r#""pair": (int, bytearray);"#,
        "unsupported Python key type",
      ),
      (r#""list": [int];"#, "unsupported Python key type"),
      (r#""x": int = 1;"#, "a Python key ends with `;`"),
      ("1: int;", "a Python key needs a string literal"),
      (r#"b"x": int;"#, "a Python key needs a string literal"),
      (r#"f"x": int;"#, "a Python key needs a string literal"),
    ] {
      write(
        root,
        "main.goo",
        &format!("use python::missing::Table; #[pyi] {owner} {{ {member} }}"),
      );
      fails(root, &["check", "main.goo"], error);
    }
  }
  write(
    root,
    "duplicate.goo",
    r#"use python::missing::Table;
#[pyi] impl Table { "λ": int; }
#[pyi] impl Table { "\u{3bb}": str; }"#,
  );
  let output = command(root, &["check", "duplicate.goo"]);
  let message = String::from_utf8_lossy(&output.stderr);
  for part in [
    r#"duplicate Python key "λ""#,
    "duplicate.goo:2:",
    "duplicate.goo:3:",
  ] {
    assert!(
      !output.status.success() && message.contains(part),
      "{message}"
    );
  }
}

#[test]
fn dictionary_views_and_snapshots_need_distinct_checked_representations() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let types = r#"
use python::{builtins as py, PyObject};
type Mapping = py::dict;
#[pyi] type Record: Mapping { "value": int; }
"#;
  for live in ["py::dict", "Mapping", "Record"] {
    write(
      root,
      "bad.goo",
      &format!(
        "{types} type Mixed = {live} | dict<str, int>; fn check(x: PyObject) -> Mixed {{ x$Mixed }}"
      ),
    );
    fails(root, &["check", "bad.goo"], "unsupported Python type check");
  }
  let program = format!(
    r#"{types}
fn read(x: Record | dict<str, int>) -> int {{
  if x is Record {{ return x["value"]; }}
  x["value"] + 1n
}}
fn main() {{
  println(read(py::dict(value: 1n)$Record), read({{"value": 1n}}));
}}
"#
  );
  write(root, "main.goo", &program);
  for host in hosts() {
    let target = if host == "extension" { "native" } else { host };
    assert_eq!(success(root, &["run", "-t", target, "main.goo"]), "1 2\n");
  }
}

#[test]
fn views_cross_dependencies_while_class_keys_stay_local() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname='client'\n[dependencies]\nproducer={path='producer'}\n[python]\ntype_paths=[]",
  );
  write(root, "producer/Goo.toml", "[package]\nname='producer'");
  write(
    root,
    "producer/src/reports.goo",
    r#"
use python::builtins::dict as Mapping;
#[pyi] pub type Report: Mapping { "value": int; }
#[pyi] pub type StrMap: Mapping {
  "value": int;
  #[protocol(getitem)] fn read(self, _: str) -> str;
}
pub fn create() -> Report { Mapping(value: 8n)$Report }
"#,
  );
  write(
    root,
    "src/client.goo",
    r#"
use producer::reports::{Report as Row, StrMap, create};
use python::builtins::dict as Dict;
#[pyi] impl Dict {
  "value": str;
  "extra": bool;
  #[protocol(getitem)] fn read(self, _: str) -> float;
}
pub fn read() -> int { create()["value"] + 1n }
pub fn fields(r: Row) -> (int, bool, float) {
  return (r.get("value", 0), r["extra"], r["other"]);
}
pub fn base(r: Dict) -> str { r["value"].upper() }
pub fn text(r: StrMap, key: str) -> (int, str, str) {
  return (r["value"], r["extra"].upper(), r[key].upper());
}
"#,
  );
  write(
    root,
    "src/other.goo",
    r#"
use producer::reports::Report;
use python::PyObject;
pub fn elsewhere(r: Report) -> (int, PyObject, PyObject) {
  return (r["value"], r["extra"], r.get("extra"));
}
"#,
  );
  let check = check_without_python(root);
  assert!(
    check.status.success(),
    "{}",
    String::from_utf8_lossy(&check.stderr)
  );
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
assert client.read() == 9
assert client.fields(dict(value=2, extra=True, other=0.5)) == (2, True, 0.5)
assert client.base(dict(value="x")) == "X"
assert client.text(dict(value=4, extra="a"), "extra") == (4, "A", "A")
marker = object()
assert client.elsewhere(dict(value=5, extra=marker)) == (5, marker, marker)
"#,
    );
  }
}

#[test]
fn explicit_keys_precede_discovered_fields_and_preserve_other_reads() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "info.py", "# Only the stub declares Row.\n");
  write(
    root,
    "info.pyi",
    "from typing import TypedDict\nclass Row(TypedDict):\n  name: int\n  number: int\n",
  );
  write(
    root,
    "client.goo",
    r#"
use python::info;
use python::builtins::dict as Mapping;
#[pyi] impl Mapping { "name": str; }
pub fn values(r: info::Row) -> (str, str, int, int) {
  return (r["name"].upper(), r.get("name", "-").upper(), r["number"], r.get("number", 0));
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
assert client.values(dict(name="goo", number=6)) == ("GOO", "GOO", 6, 6)
"#,
    );
  }
}

#[test]
fn only_literal_reads_acquire_the_declared_type() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for expression in [
    "row.count",
    "row[key]",
    r#"row["co" + "unt"]"#,
    r#"row["unknown"]"#,
    r#"row["count", 1]"#,
    "row[..]",
    "row.get(key, 0)",
    r#"row.get("unknown", 0)"#,
    r#"row.get("count", default: 0)"#,
    r#"row.get("count", [0])"#,
    r#"other.get("count", 0)"#,
  ] {
    write(
      root,
      "bad.goo",
      &format!(
        r#"
use python::{{builtins as py, collections}};
#[pyi] type Row: py::dict {{ "count": int; }}
#[pyi] impl collections::UserDict {{ "count": int; }}
fn read(row: Row, other: collections::UserDict, key: str) -> int {{ {expression} }}
"#
      ),
    );
    fails(root, &["check", "bad.goo"], "expected int, found PyObject");
  }
}

#[test]
fn one_declared_key_keeps_source_signatures_for_other_keys() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "builtins.pyi",
    r#"
class dict:
  def get(self, key: str) -> str: ...
  def __getitem__(self, key: str) -> str: ...
"#,
  );
  write(
    root,
    "client.goo",
    r#"
use python::builtins as py;
#[pyi] type Row: py::dict { "count": int; }
fn count(row: Row) -> int | None { row.get("count") }
fn other(row: Row, key: str) -> (str, str, str, str) {
  return (row["name"], row.get("name"), row[key], row.get(key));
}
"#,
  );
  success(root, &["check", "client.goo"]);
}
