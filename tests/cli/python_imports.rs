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
    assert_eq!(success(root, &["run", "demo.goo"]), section("```text\n"));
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
  fails(root, &["build", "demo.goo", "-t", "both"], "Python import");
  assert_eq!(
    fs::read(root.join("build/demo.pyc")).unwrap(),
    b"old bytecode"
  );
  assert_eq!(fs::read(root.join("build/demo.wasm")).unwrap(), b"old wasm");
  success(root, &["build", "demo.goo"]);
  success(
    root,
    &["build", "demo.goo", "-t", "python", "-o", "explicit.pyc"],
  );
  assert_eq!(
    fs::read(root.join("build/demo.pyc")).unwrap(),
    fs::read(root.join("explicit.pyc")).unwrap()
  );
  assert_eq!(fs::read(root.join("build/demo.wasm")).unwrap(), b"old wasm");
}

#[test]
fn numpy_polars_example_builds_without_optional_packages() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let file = "numpy_polars.goo";
  write(root, file, include_str!("../../examples/numpy_polars.goo"));
  for target in ["python", "pyi"] {
    success(root, &["build", file, "-t", target]);
  }
  let stub = fs::read_to_string(root.join("build/numpy_polars.pyi")).unwrap();
  assert!(stub.contains("def throughput("));
  assert!(stub.contains(
    "def rank_by_distance(points: _polars.DataFrame, query: _numpy.ndarray) -> _polars.DataFrame"
  ));
}

#[test]
#[ignore = "requires NumPy and Polars in the selected CPython environment"]
fn numpy_polars_example_reports() {
  let root = Path::new(env!("CARGO_MANIFEST_DIR"));
  let (_, guide) = include_str!("../../docs/python.md")
    .split_once("## Use NumPy and Polars")
    .unwrap();
  for target in ["python", "native"] {
    if target == "native" && goolang::native::check_host().is_err() {
      continue;
    }
    let output = success(root, &["run", "examples/numpy_polars.goo", "-t", target]);
    assert_eq!(output, rfc_sample(guide, "text"), "{target}");
    success(root, &["test", "examples/numpy_polars.goo", "-t", target]);
  }
}

#[test]
#[ignore = "requires NumPy and Polars in the selected CPython environment"]
fn numpy_polars_reports_from_python() {
  for target in python_types::hosts() {
    python_client(
      target,
      "numpy_polars",
      include_str!("../../examples/numpy_polars.goo"),
      include_str!("../fixtures/numpy_polars_reports.py"),
    );
  }
}

#[test]
#[ignore = "requires NumPy and Polars in the selected CPython environment"]
fn numpy_polars_lazy_batches() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let docs = include_str!("../../docs/python.md");
  let (_, guide) = docs
    .split_once("### Calibrate scores in a lazy Polars query")
    .unwrap();
  let (_, columns) = docs
    .split_once("## Build containers at a Python call")
    .unwrap();
  write(root, "src/main.goo", rfc_sample(guide, "rust"));
  write(root, "src/columns.goo", rfc_sample(columns, "rust"));
  let client = format!(
    "{}\n{}",
    include_str!("../fixtures/numpy_polars_lazy.py"),
    rfc_sample(guide, "python"),
  );
  let mut installed = ["numpy", "polars"]
    .map(python_types::package_type_path)
    .to_vec();
  installed.sort();
  installed.dedup();
  for paths in [vec![], installed] {
    write(
      root,
      "Goo.toml",
      &format!("[package]\nname='calibration'\n[python]\ntype_paths={paths:?}"),
    );
    for host in python_types::hosts() {
      run_python_client(root, host, "calibration", ".", &client);
    }
  }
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
