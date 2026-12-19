//! Native extension modules are loaded by the matching Python host.
#![cfg(all(target_os = "linux", target_endian = "little"))]

use goolang::{Package, native, python};
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

const GOO: &str = env!("CARGO_BIN_EXE_goo");

fn build(root: &Path, args: &[&str]) {
  let output = Command::new(GOO)
    .current_dir(root)
    .args(["build", "-t", "extension"])
    .args(args)
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
}

fn host(root: &Path, script: &str, args: &[&str]) {
  let output = Command::new(python::interpreter())
    .current_dir(root)
    .args(["-I", "-X", "dev", "-c", script])
    .args(args)
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}\n{}",
    String::from_utf8_lossy(&output.stdout),
    String::from_utf8_lossy(&output.stderr)
  );
}

#[test]
fn extension_guide_and_output_name() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let rfc = include_str!("../rfcs/0144-python-extensions.md");
  let section = |fence| {
    rfc
      .split_once(fence)
      .unwrap()
      .1
      .split_once("```")
      .unwrap()
      .0
  };
  fs::write(root.join("sample.goo"), section("```rust\n")).unwrap();
  build(root, &["sample.goo", "-o", "model.so"]);
  let code = format!(
    "import sys\nsys.path.insert(0, '.')\n{}",
    section("```python\n")
  );
  host(root, &code, &[]);
  let data = fs::read(root.join("model.so")).unwrap();
  assert!(!data.windows(9).any(|s| s == b"libpython"));
  assert!(data.windows(12).any(|s| s == b"PyInit_model"));
  build(root, &["sample.goo", "-o", "other/model.so"]);
  assert!(
    data == fs::read(root.join("other/model.so")).unwrap(),
    "temporary paths changed the extension binary"
  );
}

#[test]
fn native_extension_conversions_and_exception_cleanup() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  fs::write(
    root.join("bridge.goo"),
    include_str!("fixtures/extension.goo"),
  )
  .unwrap();
  build(root, &["bridge.goo"]);
  host(
    root,
    include_str!("fixtures/extension.py"),
    &["build/bridge.so"],
  );
}

#[test]
fn extension_diagnostics_and_lazy_imports() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  let source = root.join("sample.goo");
  fs::write(
    &source,
    "use python::absent_goo_module_144; pub fn value() -> i32 { 1 }",
  )
  .unwrap();
  build(root, &["sample.goo", "-o", "test_api.so"]);
  host(
    root,
    r#"
import sys
sys.path.insert(0, ".")
try:
  import test_api
except ModuleNotFoundError as error:
  assert error.name == "absent_goo_module_144"
else:
  raise AssertionError("missing import was ignored")
assert "test_api" not in sys.modules
"#,
    &[],
  );
  let fail = |args: &[&str], message: &str| {
    let output = Command::new(GOO)
      .current_dir(root)
      .args(args)
      .output()
      .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
      !output.status.success() && stderr.contains(message),
      "{args:?}: {stderr}"
    );
  };
  fail(
    &[
      "build",
      "-t",
      "extension",
      "sample.goo",
      "-o",
      "not-an-identifier.so",
    ],
    "invalid Python extension name",
  );
  fail(
    &["build", "-t", "extension", "sample.goo", "-o", "sample.goo"],
    "refusing to overwrite",
  );
  fail(&["test", "-t", "extension", "sample.goo"], "import");
  fs::write(&source, "pub fn run(f: (i32) => i32) -> i32 { f(1) }").unwrap();
  fail(
    &["check", "-t", "extension", "sample.goo"],
    "cannot expose parameter 1",
  );
  fs::write(
    &source,
    "struct Data { n: i32 } pub fn get() -> Data { Data { n: 1 } }",
  )
  .unwrap();
  fail(
    &["build", "-t", "extension", "sample.goo"],
    "cannot return Data",
  );
}

#[test]
#[ignore = "requires PyTorch and matching CPython development headers"]
fn byte_lm_extension_training() {
  let pkg = Package::load("workloads/byte_lm").unwrap();
  let program = pkg.check().unwrap();
  let temp = tempdir().unwrap();
  let path = temp.path().join("byte_lm.so");
  fs::write(&path, native::emit_extension(&program, "byte_lm").unwrap()).unwrap();
  let status = Command::new(python::interpreter())
    .args(["-P", "tests/byte_lm.py"])
    .arg(path)
    .arg(std::env::var("GOO_DEVICE").unwrap_or_else(|_| "cpu".into()))
    .status()
    .unwrap();
  assert!(status.success());
}
