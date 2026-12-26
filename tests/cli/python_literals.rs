use super::*;

const GUIDE: &str = include_str!("../../rfcs/0308-python-container-literals.md");
const API: &str = r#"
from typing import Any, Iterable, Mapping, Sequence

def by_name(fields: Mapping[str, Any]) -> Any:
  assert type(fields) is dict
  return fields

def rows(items: list[dict[str, Any]]) -> Any:
  assert type(items) is list and all(type(row) is dict for row in items)
  return items

def ordered(items: Sequence[Any]) -> Any:
  return items

def by_key(items: Iterable[int]) -> Any:
  return items

def nullable(items: list[Any] | None) -> Any:
  return items

def typed(items: list[float]) -> Any:
  return items
"#;

#[test]
fn json_guide_and_python_fields() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "main.goo", rfc_sample(GUIDE, "rust"));
  write(root, "table_api.py", API);
  write(
    root,
    "fresh.goo",
    include_str!("../fixtures/python_literals.goo"),
  );
  for host in hosts() {
    check_python_guide(root, host, rfc_sample(GUIDE, "text"));
    run_python_client(
      root,
      host,
      "fresh",
      "fresh.goo",
      include_str!("../fixtures/python_literals.py"),
    );
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
}

#[test]
fn fresh_inputs_keep_declared_contracts() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "table_api.py", API);
  for (body, error) in [
    (r#"let xs = [1, "two"];"#, "expected i32, found str"),
    (
      r#"let d = {"a": [1], "b": ["two"]};"#,
      "expected i32, found str",
    ),
    ("let xs = [];", "cannot infer the element type"),
    (r#"explicit([1, "two"]);"#, "expected i32, found str"),
    (r#"typed([1.0, "two"]);"#, "expected float, found str"),
    ("table_api::by_name({3: true});", "expected str, found i32"),
    ("table_api::rows([{3: true}]);", "expected str, found i32"),
    (
      "table_api::ordered(());",
      "expected collections.abc.Sequence",
    ),
    (
      r#"table_api::typed([1.0, "two"]);"#,
      "expected float, found str",
    ),
    (
      r#"table_api::by_key({"id": 3});"#,
      "expected int, found str",
    ),
    ("f(**{0: 1});", "dictionary with string keys"),
    ("f([{ return; }, missing]);", "unknown name `missing`"),
  ] {
    let source = format!(
      r#"
use python::{{PyObject, table_api}};
fn explicit(x: PyObject) {{}}
fn typed(xs: [float]) {{}}
fn test(f) {{ {body} }}
"#
    );
    write(root, "main.goo", &source);
    fails(root, &["check", "main.goo"], error);
  }
}
