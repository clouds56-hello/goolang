use super::*;

fn check(target: &str, script: &str) {
  python_client(
    target,
    "identity",
    include_str!("../fixtures/python_identity.goo"),
    script,
  );
}

#[test]
fn bytecode() {
  check("python", include_str!("../fixtures/python_identity.py"));
}

#[cfg(all(target_os = "linux", target_endian = "little"))]
#[test]
fn extension() {
  check("extension", include_str!("../fixtures/python_identity.py"));
}

#[test]
#[ignore = "requires PyTorch in the selected CPython environment"]
fn tensors() {
  for target in ["python", "extension"] {
    if target == "extension" && goolang::native::check_host().is_err() {
      continue;
    }
    check(
      target,
      include_str!("../fixtures/python_identity_tensors.py"),
    );
  }
}

#[test]
fn guide_and_host_selection() {
  let rfc = include_str!("../../rfcs/0231-python-identity.md");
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
fn union_members_and_python_identity_have_separate_requirements() {
  let dir = tempdir().unwrap();
  for (body, diagnostic) in [
    ("x is 1;", "expected a type, reference name or singleton"),
    (
      "x is not \"missing\";",
      "expected a type, reference name or singleton",
    ),
    ("let y = 2; x is y;", "requires a PyObject, bool or None"),
    (
      "let y = [x]; x is not y;",
      "requires a PyObject, bool or None",
    ),
    ("x is [i32];", "expects a name or singleton"),
    (
      "x is Option<PyObject>;",
      "expects a name without type arguments",
    ),
    ("x is missing;", "unknown name"),
    (
      "let same: PyObject = x is x;",
      "expected PyObject, found bool",
    ),
    ("x is x.field;", "no field `field` on bool"),
    ("x is (1 + 2);", "requires a PyObject, bool or None"),
    ("x is not (missing());", "unknown"),
    ("x is (x())[0];", "bool"),
    (
      "let value: PyObject | i32 = x; value is (x.tag);",
      "computed identity reference requires a PyObject",
    ),
    ("1 is not (x.tag);", "requires a PyObject on the left"),
    ("x is x();", "cannot call a value of type bool"),
    ("let y: i32 | None = 1; y is true;", "requires a PyObject"),
    ("let y: i32 | str = 1; y is not None;", "is not a member of"),
    (
      "let mut y: i32 | str = 1; if y is not str { y + 1; }",
      "invalid operands",
    ),
    (
      "let y: i32 | str = 1; if y is not str && let true = false {} else { y.len(); }",
      "len",
    ),
    ("None is x;", "must be a union, an exception or a PyObject"),
  ] {
    write(
      dir.path(),
      "bad.goo",
      &format!("use python::PyObject; fn bad(x: PyObject) {{ {body} }}"),
    );
    fails(dir.path(), &["check", "bad.goo"], diagnostic);
  }
}

#[test]
fn lexical_identity_operands_keep_macro_and_file_scope() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  write(root, "Goo.toml", "[package]\nname='predicates'");
  write(
    root,
    "src/predicates.goo",
    r#"
    macro saved($input) {
      let local = $input;
      let other = local;
      other is local && py::type(other) is expected &&
        $input is (container(item: local).item) && local is ($input)
    }
    use python::builtins as py;
    use python::builtins::list as expected;
    use python::types::SimpleNamespace as container;
    "#,
  );
  let source = r#"
    fn main() {
      let local = py::list([1]);
      let other = py::dict();
      println(#saved(local), #saved(other), py::type(other) is expected);
    }
    use python::builtins as py;
    use python::builtins::dict as expected;
  "#;
  write(root, "src/main.goo", source);
  fails(root, &["check", "."], "unknown macro `saved`");
  write(
    root,
    "src/main.goo",
    &format!("{source}use predicates::saved;"),
  );
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(
      success(root, &["run", "-t", target, "."]),
      "true false true\n"
    );
  }
}

#[test]
fn computed_guide_and_operator_recovery() {
  let rfc = include_str!("../../rfcs/0242-python-identity-expressions.md");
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
  // Both tokens may initially look like the end of a generic type.
  // A failed type parse must leave the expression's tokens intact.
  for op in [">>", ">="] {
    goolang::parse(&format!("fn test() {{ x is (a < b {op} c); }}")).unwrap();
  }
  let nested = format!("{}item(){}", "x is (".repeat(90), ")".repeat(90));
  let err = goolang::parse(&format!("fn test() {{ {nested}; }}")).unwrap_err();
  assert!(err.to_string().contains("nesting limit"));
}
