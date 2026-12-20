use super::*;

fn check(target: &str) {
  python_client(
    target,
    "access",
    include_str!("../fixtures/python_slices.goo"),
    include_str!("../fixtures/python_slices.py"),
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
  let rfc = include_str!("../../rfcs/0209-python-slices.md");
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
fn python_keys_keep_static_boundaries() {
  let dir = tempdir().unwrap();
  for (body, diagnostic) in [
    ("let n: int = x[..];", "expected int, found PyObject"),
    ("let n: int = x[.., 0];", "expected int, found PyObject"),
    ("x[1, 3] *= 2;", "Python object assignment only supports"),
    ("x[..] += [1];", "slice assignment only supports"),
    ("x[..=0] = 2;", "Python slices require an exclusive stop"),
    (
      "let a = x[0, ..=1];",
      "Python slices require an exclusive stop",
    ),
    ("let a = x[..=, 1];", "expected a last index"),
    ("let a = x[0,,1];", "expected an expression"),
    ("let a = x[];", "expected an expression"),
    ("let a = x[1, Box { a: 2 }];", "cannot pass Box directly"),
    ("x[Box { a: 1 }..] = 0;", "cannot pass Box directly"),
    (
      "let a = [1, 2]; let b = a[0, 1];",
      "requires a Python object",
    ),
    ("let mut a = [1]; a[.., 0] = 5;", "requires a Python object"),
    ("let a = [1]; a[..] = [2];", "cannot assign to immutable"),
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
fn tensor_views() {
  for target in ["python", "extension"] {
    if target == "extension" && goolang::native::check_host().is_err() {
      continue;
    }
    python_client(
      target,
      "access",
      include_str!("../fixtures/python_slices.goo"),
      include_str!("../fixtures/python_slice_views.py"),
    );
  }
}
