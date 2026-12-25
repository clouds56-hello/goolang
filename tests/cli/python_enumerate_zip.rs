use super::*;

const GUIDE: &str = include_str!("../../rfcs/0275-python-enumerate-zip.md");

#[test]
fn nested_python_iterator_guide_checks_every_tuple_field() {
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
  for (statement, message) in [
    ("let score: int = name;", "expected int, found str"),
    ("let label: str = score;", "expected str, found int"),
    ("let index: i32 = i;", "expected i32, found int"),
  ] {
    write(
      root,
      "bad.goo",
      &program.replace("println(i,", &format!("{statement} println(i,")),
    );
    fails(root, &["check", "bad.goo"], message);
  }
}

#[test]
fn python_controls_pairing_indices_strictness_and_consumption() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "Goo.toml", "[package]\nname='client'");
  write(
    root,
    "iterable_api.py",
    include_str!("../fixtures/iterable_api.py"),
  );
  write(
    root,
    "src/main.goo",
    include_str!("../fixtures/enumerate_zip.goo"),
  );
  write(
    root,
    "src/local.goo",
    r#"
use python::{builtins as py, PyObject};
use python::typing::Iterable;
#[pyi] fn py::enumerate(_: Iterable<str>) -> PyObject;
#[pyi] fn py::zip(_: Iterable<str>, _: Iterable<int>) -> PyObject;

multi fn known(_: [PyObject]) -> bool { false }
multi fn known(_: [str]) -> bool { true }
pub fn declared(a: Iterable<str>, b: Iterable<int>) {
  for (_, x) in py::enumerate(a) { assert(!known([x])); }
  for (x, _) in py::zip(a, b) { assert(!known([x])); }
}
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
      include_str!("../fixtures/enumerate_zip.py"),
    );
  }
}
