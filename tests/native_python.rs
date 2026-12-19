//! Explicit imports opt a program into CPython embedding. Checking and
//! portable compilation must still work without any Python toolchain.
#![cfg(all(target_os = "linux", target_endian = "little"))]

use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

const GOO: &str = env!("CARGO_BIN_EXE_goo");

fn compile(dir: &Path, src: &str, name: &str) -> std::path::PathBuf {
  let source = dir.join(format!("{name}.goo"));
  fs::write(&source, src).unwrap();
  let output = dir.join(name);
  let result = Command::new(GOO)
    .args(["build", "-t", "native"])
    .arg(&source)
    .arg("-o")
    .arg(&output)
    .env("GOO_TEST_MARKER", dir.join("marker"))
    .env("PYTHONPATH", dir)
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  output
}

#[test]
fn embedding_guide_and_library_diagnostic() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let rfc = include_str!("../rfcs/0143-native-python.md");
  let section = |fence| {
    rfc
      .split_once(fence)
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  let app = compile(root, section("```rust\n"), "guide");
  let output = Command::new(app).output().unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(output.stdout, section("```text\n").as_bytes());
  let src = "use python::math; pub fn root(n: float) -> float { float(math::sqrt(n)) }";
  fs::write(root.join("lib.goo"), src).unwrap();
  for command in ["check", "build"] {
    let result = Command::new(GOO)
      .current_dir(root)
      .args([command, "-t", "native", "lib.goo"])
      .output()
      .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("native C library"));
  }
  let test = "#[test] fn can_call() { assert(root(81.0) == 9.0); }";
  fs::write(root.join("lib.goo"), format!("{src}\n{test}")).unwrap();
  let result = Command::new(GOO)
    .current_dir(root)
    .args(["test", "-t", "native", "lib.goo"])
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
}

#[test]
fn python_objects_gc_order_and_snapshot_conversions() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  fs::write(
    root.join("native_python.py"),
    include_str!("fixtures/native_python.py"),
  )
  .unwrap();
  let app = compile(root, include_str!("fixtures/native_python.goo"), "demo");
  let marker = root.join("marker");
  assert!(!marker.exists());
  let output = Command::new(app)
    .env("GOO_TEST_MARKER", &marker)
    .env("PYTHONPATH", root)
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(fs::read_to_string(marker).unwrap(), "loaded");
  assert_eq!(String::from_utf8(output.stdout).unwrap(), "['ok'] 茶\n");
}

#[test]
fn import_and_call_failures_preserve_python_errors_and_output() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let app = compile(
    root,
    "use python::no_such_module_goo_143; fn main() { println(1); }",
    "missing",
  );
  let missing = Command::new(app).output().unwrap();
  assert!(!missing.status.success() && missing.stdout.is_empty());
  assert!(String::from_utf8_lossy(&missing.stderr).contains("ModuleNotFoundError"));

  let app = compile(
    root,
    r#"
    use python::builtins as py;
    use python::math;
    fn main() {
      println("goo");
      py::print("python");
      math::sqrt(-1.0);
      println("unreachable");
    }
  "#,
    "error",
  );
  let fail = Command::new(app).output().unwrap();
  assert!(!fail.status.success());
  assert_eq!(fail.stdout, b"goo\npython\n");
  assert!(String::from_utf8_lossy(&fail.stderr).contains("ValueError"));
}

#[test]
fn portable_native_programs_have_no_python_dependency() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let run = |command: &str| {
    Command::new(GOO)
      .current_dir(root)
      .env("GOO_PYTHON_CONFIG", root.join("absent"))
      .args([command, "app.goo", "-t", "native"])
      .output()
      .unwrap()
  };
  fs::write(root.join("app.goo"), "fn main() { println(42); }").unwrap();
  assert!(run("build").status.success());
  let path = root.join("build/app");
  let binary = fs::read(&path).unwrap();
  assert!(!binary.windows(9).any(|s| s == b"libpython"));
  fs::write(root.join("app.goo"), "use python::math; fn main() {}").unwrap();
  assert!(run("check").status.success());
  let fail = run("build");
  assert!(!fail.status.success());
  assert!(String::from_utf8_lossy(&fail.stderr).contains("GOO_PYTHON_CONFIG"));
  assert_eq!(fs::read(path).unwrap(), binary);
}
