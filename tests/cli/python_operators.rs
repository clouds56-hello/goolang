use super::*;

fn check(target: &str) {
  python_client(
    target,
    "arithmetic",
    include_str!("../fixtures/python_operators.goo"),
    include_str!("../fixtures/python_operators.py"),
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
fn guide_and_host_selection() {
  let rfc = include_str!("../../rfcs/0207-python-arithmetic.md");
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
fn arithmetic_preserves_static_boundaries() {
  let dir = tempdir().unwrap();
  for (body, diagnostic) in [
    ("let n: int = x + 1;", "expected int, found PyObject"),
    ("let mut n = 4; n += x;", "expected i32, found PyObject"),
    ("x.name += 1;", "Python object assignment only supports"),
    ("x[0] *= 1;", "Python object assignment only supports"),
    ("let n = x + [1];", "requires a scalar or PyObject"),
    ("let m = x * Box { a: 1 };", "requires a scalar or PyObject"),
    ("let m = x + bytearray(2);", "requires a scalar or PyObject"),
    ("let ok = !x;", "expected bool, found PyObject"),
    ("if x + 2 {}", "expected bool, found PyObject"),
    ("let ok = x == x;", "invalid operands for Eq"),
    ("let ok = x < x;", "invalid operands for Lt"),
    ("let total = [x, x].sum();", "sum requires numeric elements"),
  ] {
    write(
      dir.path(),
      "bad.goo",
      &format!("use python::PyObject; struct Box {{ a: i32 }} fn bad(x: PyObject) {{ {body} }}"),
    );
    fails(dir.path(), &["check", "bad.goo"], diagnostic);
  }
}
