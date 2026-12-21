use super::*;

const DEFAULTS: &str = include_str!("../../rfcs/0272-python-typed-dict-get.md");

#[test]
fn guide_handles_both_a_default_and_an_optional_field() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let program = rfc_sample(DEFAULTS, "rust");
  write(root, "batches.py", rfc_sample(DEFAULTS, "python"));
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
    assert_eq!(output.stdout, rfc_sample(DEFAULTS, "text").as_bytes());
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
  for (old, new, message) in [
    (
      "let label =",
      "let label: int =",
      "expected int, found int | None",
    ),
    (
      "let source =",
      "let source: int =",
      "expected int, found str",
    ),
  ] {
    write(root, "bad.goo", &program.replace(old, new));
    fails(root, &["check", "bad.goo"], message);
  }
}

#[test]
fn python_owns_lookup_eager_defaults_overrides_and_errors() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write_api(root);
  write(root, "Goo.toml", "[package]\nname='client'");
  write(
    root,
    "src/main.goo",
    include_str!("../fixtures/typed_dict_get.goo"),
  );
  write(
    root,
    "src/local.goo",
    r#"
use python::api;
use python::builtins::dict as Mapping;
#[pyi] impl Mapping { fn get(self, _: str) -> str; }
pub fn local(row: api::Batch) -> str { row.get("count").upper() }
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
      include_str!("../fixtures/typed_dict_get.py"),
    );
  }
}

#[test]
fn only_proven_live_results_participate_in_overload_selection() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write_api(root);
  write(
    root,
    "dispatch.pyi",
    r#"
from typing import overload

@overload
def classify(x: int) -> str: ...
@overload
def classify(x: str) -> bool: ...

class Other:
  def get(self, key: str, default: int) -> bool: ...
"#,
  );
  let source = r#"
use python::{api, dispatch, PyObject};
type Row = api::Batch;

fn take(r: Row, other: dispatch::Other) -> (str, bool, bool, int | None, int | str, int) {
  (
    dispatch::classify(r.get("count", 0)),
    dispatch::classify(r.get("source", "train")),
    other.get("count", 0),
    r.get("count", None),
    r.get("count", "missing"),
    r.get("items", r.get("count", 0))
  )
}
"#;
  write(root, "main.goo", source);
  success(root, &["check", "main.goo"]);
  for (expr, message) in [
    (r#"r.get("count")"#, "int | None"),
    (r#"r.get("count", 1)"#, "found int"),
    (r#"r.get("count", false)"#, "bool | int"),
    (r#"r.get("source")"#, "str | None"),
    (r#"r.get("tag", "ok")"#, "found str"),
    (r#"r.get("label", "none")"#, "str | None"),
    (r#"r.get("pair")"#, "None | (str, boxes.Token)"),
    (r#"r.get("count", x)"#, "found PyObject"),
    (r#"r.get("count", [0])"#, "found PyObject"),
    (r#"r.get("count", *x)"#, "found PyObject"),
    (r#"r.get("count", default: 0)"#, "found PyObject"),
    (r#"r.get("count", 2, 3)"#, "found PyObject"),
    (r#"r.get("codes", 0)"#, "found PyObject"),
    (r#"r.get("unknown", 0)"#, "found PyObject"),
    (r#"r.get(k, 0)"#, "found PyObject"),
    (r#"r.get("co" + "unt")"#, "found PyObject"),
    (r#"r.get()"#, "found PyObject"),
    (r#"x.get("count", 0)"#, "found PyObject"),
  ] {
    write(
      root,
      "bad.goo",
      &format!("{source}\nfn bad(r: Row, x: PyObject, k: str) -> bytes {{ {expr} }}"),
    );
    fails(root, &["check", "bad.goo"], message);
  }
}
