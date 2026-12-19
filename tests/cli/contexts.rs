use super::*;

#[test]
fn contexts_guide_and_lexical_errors() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let guide = include_str!("../../rfcs/0148-python-contexts.md");
  let section = |fence| {
    guide
      .split_once(fence)
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  write(root, "lines.goo", section("```rust\n"));
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(
      success(root, &["run", "-t", target, "lines.goo"]),
      section("```text\n")
    );
  }
  fails(root, &["check", "-t", "wasm", "lines.goo"], "Python import");
  for (body, expected) in [
    (
      r#"let path = "abc"; with path {}"#,
      "expected PyObject, found str",
    ),
    ("with ctx as v {} println(v);", "unknown name `v`"),
    (
      "with ctx as v { v = ctx; }",
      "cannot assign to immutable `v`",
    ),
    ("with ctx { 1 }", "expected (), found i32"),
    ("with ctx as {}", "expected an identifier"),
  ] {
    let source = format!("use python::PyObject; fn bad(ctx: PyObject) {{ {body} }}");
    write(root, "bad.goo", &source);
    fails(root, &["check", "bad.goo"], expected);
  }
  write(
    root,
    "plain.goo",
    "fn with(x: i32) -> i32 { x } fn main() { with(2); let with = 3; println(with); }",
  );
  both(root, "plain.goo", "3\n");
}

#[test]
fn contexts_share_the_same_python_protocol() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "contexts.goo",
    include_str!("../fixtures/contexts.goo"),
  );
  let mut run = Command::new(goolang::python::interpreter());
  run.args(["-I", "-S", "-X", "dev", "tests/contexts.py"]);
  for (target, output) in [("python", "contexts.pyc"), ("extension", "contexts.so")] {
    if target == "extension" && goolang::native::check_host().is_err() {
      continue;
    }
    success(root, &["build", "contexts.goo", "-t", target, "-o", output]);
    run.arg(root.join(output));
  }
  assert!(run.status().unwrap().success());
}

#[test]
fn contexts_preserve_outer_bindings_across_large_exception_ranges() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let statements = (0..310)
    .map(|i| format!("total += {i};\n"))
    .collect::<String>();
  let src = format!(
    r#"
    use python::contextlib::{{nullcontext, suppress}};
    use python::builtins as py;
    fn bad() {{ py::int("broken"); }}
    fn main() {{
      let value = 7;
      let mut total = 0;
      with nullcontext(3) as value {{
        with suppress(py::ValueError) {{
          {statements}
          bad();
          total = -1;
        }}
        total += i32(value);
      }}
      println(total + value);
    }}
  "#
  );
  write(root, "large.goo", &src);
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(
      success(root, &["run", "-t", target, "large.goo"]),
      "47905\n"
    );
  }
}

#[test]
fn contexts_unwind_through_many_nested_managers() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let mut src = String::from(
    r#"
    use python::contextlib::{nullcontext, suppress};
    use python::builtins as py;
    fn main() {
      with suppress(py::KeyError) {
    "#,
  );
  src.push_str(&"with nullcontext() {\n".repeat(36));
  src.push_str("py::dict()[123];\n");
  src.push_str(&"}\n".repeat(36));
  src.push_str("} println(7); }");
  write(root, "deep.goo", &src);
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    assert_eq!(success(root, &["run", "-t", target, "deep.goo"]), "7\n");
  }
}
