use super::*;

fn check(target: &str, script: &str) {
  python_client(
    target,
    "membership",
    include_str!("../fixtures/python_membership.goo"),
    script,
  );
}

#[test]
fn bytecode() {
  check("python", include_str!("../fixtures/python_membership.py"));
}

#[cfg(all(target_os = "linux", target_endian = "little"))]
#[test]
fn extension() {
  check(
    "extension",
    include_str!("../fixtures/python_membership.py"),
  );
}

#[test]
#[ignore = "requires NumPy and PyTorch in the selected CPython environment"]
fn tensors() {
  for target in ["python", "extension"] {
    if target == "extension" && goolang::native::check_host().is_err() {
      continue;
    }
    check(
      target,
      include_str!("../fixtures/python_membership_tensors.py"),
    );
  }
}

#[test]
fn guide_and_host_selection() {
  let rfc = include_str!("../../rfcs/0230-python-membership.md");
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "guide.goo", rfc_sample(rfc, "rust"));
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    let output = success(root, &["run", "-t", target, "guide.goo"]);
    assert_eq!(output, rfc_sample(rfc, "text"));
  }
  fails(root, &["check", "guide.goo", "-t", "wasm"], "Python import");
}

#[test]
fn operators_ignore_named_functions_in_lexical_scope() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let source = r#"
    use python::{PyObject, builtins as py};

    fn contains(x: PyObject, key: str) -> i32 { 14 }

    fn main() {
      let inputs = py::dict(ids: 7);
      println("ids" in inputs, "mask" not in inputs, contains(inputs, "ids"));
      let contains = (x: PyObject, s: str) => 15;
      println("ids" not in inputs, "mask" in inputs, contains(inputs, "ids"));
    }
  "#;
  write(root, "scoped.goo", source);
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    let output = success(root, &["run", "-t", target, "scoped.goo"]);
    assert_eq!(output, "true true 14\nfalse false 15\n");
  }
}

#[test]
fn membership_is_boolean_and_static_probes_keep_their_types() {
  let dir = tempdir().unwrap();
  for (body, diagnostic) in [
    (
      "let result: PyObject = x in x;",
      "expected PyObject, found bool",
    ),
    ("let n: i32 = 2 not in x;", "expected i32, found bool"),
    ("x in [x];", "invalid operands for Eq"),
    ("x not in [1];", "invalid operands for Eq"),
    ("x in 1;", "membership requires a collection"),
    ("[1, 2] in x;", "membership requires a scalar or PyObject"),
    (
      "(x, x) not in x;",
      "membership requires a scalar or PyObject",
    ),
    (
      "contains(x, bytearray(2));",
      "membership requires a scalar or PyObject",
    ),
    (
      "Box { a: 4 } in x;",
      "membership requires a scalar or PyObject",
    ),
    ("if key not x {}", "expected `{`"),
  ] {
    write(
      dir.path(),
      "bad.goo",
      &format!(
        "use python::PyObject; struct Box {{ a: i32 }} fn bad(x: PyObject, key: str) {{ {body} }}"
      ),
    );
    fails(dir.path(), &["check", "bad.goo"], diagnostic);
  }
}
