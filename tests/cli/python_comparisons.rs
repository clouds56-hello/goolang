use super::*;

fn check(target: &str) {
  python_client(
    target,
    "comparisons",
    include_str!("../fixtures/python_comparisons.goo"),
    include_str!("../fixtures/python_comparisons.py"),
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
  let rfc = include_str!("../../rfcs/0217-python-comparisons.md");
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
fn masks_require_explicit_truth_and_static_equality_stays_boolean() {
  let dir = tempdir().unwrap();
  for (body, diagnostic) in [
    ("let ok: bool = x == x;", "expected bool, found PyObject"),
    ("let n: int = x < 2;", "expected int, found PyObject"),
    ("if x >= 3 {}", "expected bool, found PyObject"),
    ("let ok = true && x != 4;", "expected bool, found PyObject"),
    ("let ok = !(x >= 5);", "expected bool, found PyObject"),
    ("let a = [x] == [x];", "invalid operands for Eq"),
    ("let a = (1, x) != (1, x);", "invalid operands for Eq"),
    ("x <= [1];", "comparison requires a scalar or PyObject"),
    ("[1] < x;", "comparison requires a scalar or PyObject"),
    (
      "x == bytearray(2);",
      "comparison requires a scalar or PyObject",
    ),
    ("let bad = 1 < 2 < 3;", "invalid operands for Lt"),
  ] {
    write(
      dir.path(),
      "bad.goo",
      &format!("use python::PyObject; struct Box {{ a: i32 }} fn bad(x: PyObject) {{ {body} }}"),
    );
    fails(dir.path(), &["check", "bad.goo"], diagnostic);
  }
}

#[test]
#[ignore = "requires NumPy and PyTorch in the selected CPython environment"]
fn tensor_masks() {
  for target in ["python", "extension"] {
    if target == "extension" && goolang::native::check_host().is_err() {
      continue;
    }
    python_client(
      target,
      "comparisons",
      include_str!("../fixtures/python_comparisons.goo"),
      include_str!("../fixtures/python_masks.py"),
    );
  }
}
