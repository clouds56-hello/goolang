use super::*;

#[test]
fn python_imports_guide_and_target_selection() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for guide in [
    include_str!("../../rfcs/0141-python-imports.md"),
    include_str!("../../docs/python.md"),
  ] {
    let section = |fence| {
      guide
        .split_once(fence)
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0
    };
    write(root, "demo.goo", section("```rust\n"));
    assert_eq!(
      success(root, &["run", "-t", "python", "demo.goo"]),
      section("```text\n")
    );
  }
  success(root, &["check", "demo.goo"]);
  success(root, &["check", "-t", "python", "demo.goo"]);
  for command in ["check", "run", "build", "test"] {
    fails(
      root,
      &[command, "-t", "wasm", "demo.goo"],
      "Use --target python",
    );
  }
  write(root, "build/demo.pyc", "old bytecode");
  write(root, "build/demo.wasm", "old wasm");
  fails(root, &["build", "demo.goo"], "Python import");
  assert_eq!(
    fs::read(root.join("build/demo.pyc")).unwrap(),
    b"old bytecode"
  );
  assert_eq!(fs::read(root.join("build/demo.wasm")).unwrap(), b"old wasm");
}

#[test]
fn python_imports_run_only_when_the_artifact_loads() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  write(
    root,
    "Goo.toml",
    "[package]\nname = 'app'\n[dependencies]\nhelper = { path = 'dep' }",
  );
  write(root, "dep/Goo.toml", "[package]\nname = 'dep'");
  write(
    root,
    "dep/src/lib.goo",
    "use python::goo_test_lib::answer; pub fn get() -> i32 { i32(answer()) }",
  );
  write(
    root,
    "src/main.goo",
    r#"
    use helper::get;
    fn main() { println(get()); }
    #[test]
    fn imports_work() { assert(get() == 42); }
  "#,
  );
  write(
    root,
    "modules/goo_test_lib.py",
    r#"
from pathlib import Path
Path("loaded").write_text("yes")

def answer():
  return 42
"#,
  );
  let run = |args: &[&str]| {
    let output = Command::new(GOO)
      .current_dir(root)
      .env("PYTHONPATH", root.join("modules"))
      .args(["--python-version", support::python_version()])
      .args(args)
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{:?} {}",
      args,
      String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
  };
  run(&["check"]);
  run(&["build", "-t", "python"]);
  run(&["test", "-t", "python", "--list"]);
  assert!(!root.join("loaded").exists());
  fails(root, &["check", "-t", "wasm"], "goo_test_lib.answer");
  assert_eq!(run(&["run", "-t", "python"]), "42\n");
  assert!(root.join("loaded").is_file());
  assert!(run(&["test", "-t", "python"]).contains("1 passed"));
}

#[test]
fn python_imports_are_lexical_and_preserve_goo_names() {
  let temp = tempdir().unwrap();
  let dir = temp.path();
  write(
    dir,
    "scope.goo",
    r#"
    use python::math as m;
    fn main() {
      println(float(m::sqrt(16.0)));
      {
        println(m::basename("/a/b"));
        use python::os::path as m;
      }
      let root = (x: i32) => x + 7;
      println(root(2), float(m::sqrt(25.0)));
    }
    use python::math::sqrt as root;
  "#,
  );
  assert_eq!(
    success(dir, &["run", "scope.goo", "-t", "python"]),
    "4.0\nb\n9 5.0\n"
  );
  write(dir, "Goo.toml", "[package]\nname = 'own'");
  write(dir, "src/python.goo", "fn value() -> i32 { 3 }");
  write(
    dir,
    "src/main.goo",
    "use python::value; fn main() { println(value()); }",
  );
  both(dir, ".", "3\n");
}

#[test]
fn python_imports_reject_invalid_bindings_and_conversions() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  for (source, message) in [
    ("pub use python::math;", "cannot be re-exported"),
    ("use mod python::math;", "does not take `mod`"),
    (
      "use python::math; use python::math;",
      "duplicate package name",
    ),
    (
      "use python::math; fn main() { sqrt(3); }",
      "unknown function",
    ),
    (
      "use python::math; fn main() { let x: float = math::sqrt(3); }",
      "expected float, found PyObject",
    ),
    (
      "use python::math; fn main() { math::sqrt::<int>(4); }",
      "cannot take Goo type arguments",
    ),
    (
      "use python::math; fn main() { math::sqrt(x: 3, x: 4); }",
      "duplicate named argument",
    ),
    (
      "use python::math; fn main() { math::sqrt((n: i32) => n); }",
      "directly to Python",
    ),
    ("fn foo(p: PyObject) {}", "unknown type"),
    (
      "fn f() { use python::math; } fn g() { math::sqrt(9); }",
      "math",
    ),
  ] {
    write(root, "bad.goo", source);
    fails(root, &["check", "bad.goo"], message);
  }
  write(
    root,
    "unused.goo",
    "use python::PyObject; pub fn passthrough(x: PyObject) -> PyObject { x }",
  );
  fails(root, &["build", "-t", "wasm", "unused.goo"], "PyObject");
  write(
    root,
    "missing.goo",
    "use python::missing_goo_module_414; fn main() {}",
  );
  success(root, &["build", "-t", "python", "missing.goo"]);
  fails(
    root,
    &["run", "-t", "python", "missing.goo"],
    "ModuleNotFoundError",
  );
}
