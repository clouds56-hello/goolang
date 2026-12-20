use super::*;

fn check(target: &str) {
  python_client(
    target,
    "python_callable",
    include_str!("../fixtures/python_callable.goo"),
    include_str!("../fixtures/python_callable.py"),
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
fn guide() {
  let guide = include_str!("../../rfcs/0258-python-callable-ascription.md");
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(root, "main.goo", rfc_sample(guide, "rust"));
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(
      success(root, &["run", "-t", target, "main.goo"]),
      rfc_sample(guide, "text")
    );
  }
  fails(root, &["check", "-t", "wasm", "main.goo"], "Python import");
}

#[test]
fn incompatible_arguments_and_signatures() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for (body, message) in [
    (r#"obj$((int) => int)("wrong");"#, "expected int, found str"),
    ("obj$((int) => int)();", "expected 1"),
    (
      "obj$((int) => set<int>);",
      "unsupported Python callable result",
    ),
    (
      "obj$((Point) => int);",
      "cannot pass Point directly to Python",
    ),
    ("3$((int) => int);", "found i32"),
  ] {
    write(
      root,
      "bad.goo",
      &format!(
        "use python::PyObject; struct Point {{ x: int }} fn test(obj: PyObject) {{ {body} }}"
      ),
    );
    fails(root, &["check", "-t", "python", "bad.goo"], message);
  }
}
