use super::*;

fn check(target: &str) {
  python_client(
    target,
    "attempt",
    include_str!("../fixtures/python_attempt.goo"),
    include_str!("../fixtures/python_attempt.py"),
  );
}

#[test]
fn bytecode() {
  check("python");
}

#[cfg(all(target_os = "linux", target_endian = "little"))]
#[test]
fn extension() {
  check("extension");
}

#[test]
fn guide_and_target_selection() {
  let rfc = include_str!("../../rfcs/0248-python-attempt.md");
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "guide.goo", rfc_sample(rfc, "rust"));
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    let output = success(root, &["run", "-t", target, "guide.goo"]);
    assert_eq!(output, "8\nKeyError\n");
  }
  write(
    root,
    "pure.goo",
    "use python::PyObject; fn main() { PyObject::attempt(() => 3); }",
  );
  fails(root, &["check", "pure.goo", "-t", "wasm"], "Python import");
  write(
    root,
    "local.goo",
    "struct PyObject {} impl PyObject { fn attempt(n: i32) -> i32 { n } }
    fn main() { println(PyObject::attempt(12)); }",
  );
  both(root, "local.goo", "12\n");
}

#[test]
fn operation_requires_a_zero_argument_function() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  for (expression, diagnostic) in [
    ("PyObject::attempt()", "expected 1 argument, found 0"),
    (
      "PyObject::attempt(() => 1, () => 2)",
      "expected 1 argument, found 2",
    ),
    (
      "PyObject::attempt(value)",
      "expected () => _, found PyObject",
    ),
    ("PyObject::attempt(0)", "expected () => _, found i32"),
    (
      "PyObject::attempt((n: int) => n)",
      "expected 0 arguments, found 1",
    ),
    (
      "PyObject::attempt(with_default)",
      "expected () => _, found (str) => str",
    ),
    (
      "PyObject::attempt(f: () => 1)",
      "named arguments require a declared function",
    ),
    (
      "PyObject::attempt::<int>(() => 1)",
      "does not take type arguments",
    ),
    (
      "let r: Result<str, PyObject> = PyObject::attempt(() => 2)",
      "expected str, found i32",
    ),
    (
      "let r: Result<i32, str> = PyObject::attempt(() => 2)",
      "expected Result<i32, str>, found Result<i32, PyObject>",
    ),
  ] {
    let source = format!(
      r#"use python::PyObject;
      fn with_default(s: str = "ok") -> str {{ s }}
      fn check(value: PyObject) {{ {expression}; }}
      fn main() {{}}"#
    );
    write(root, "bad.goo", &source);
    fails(root, &["check", "bad.goo"], diagnostic);
  }
  write(root, "bad.goo", "fn main() { PyObject::attempt(() => 1); }");
  fails(root, &["check", "bad.goo"], "unknown type `PyObject`");
}
