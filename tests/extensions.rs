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
fn goo_contexts_in_an_extension_without_python_imports() {
  let temp = tempdir().unwrap();
  let root = temp.path();
  fs::write(
    root.join("stages.goo"),
    r#"
    struct Stage { ready: bool }
    impl Stage {
      fn enter(self) -> i32 { 7 }
      fn exit(self) { assert(self.ready); }
    }
    pub fn read(ready: bool, index: i32) -> i32 {
      with number = (Stage { ready }) { return [number][index]; }
    }
    "#,
  )
  .unwrap();
  build(root, &["stages.goo", "-o", "stages.so"]);
  host(
    root,
    r#"
import sys
sys.path.insert(0, ".")
import stages

def check(ready, index, *errors):
  original = sys.exception()
  try:
    stages.read(ready, index)
  except (IndexError, AssertionError) as error:
    for kind, message in errors:
      assert type(error) is kind and str(error) == message, error
      error = error.__context__
    assert error is original
  else:
    raise AssertionError("missing error")

try:
  raise ValueError("caller")
except ValueError as prior:
  bounds = (IndexError, "list index out of bounds")
  failed = (AssertionError, "assertion failed")
  check(True, 1, bounds)
  check(False, 0, failed)
  check(False, 1, failed, bounds)
  assert sys.exception() is prior
assert stages.read(True, 0) == 7
assert sys.exception() is None
    "#,
    &[],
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
  for ty in [
    "(i32) => Data",
    "Bad | None",
    "Step | str",
    "Step | str | None",
    "Step | Other | None",
    "[Step | None]",
    "(Step | None, int)",
  ] {
    fs::write(
      &source,
      format!(
        "struct Data {{ n: i32 }} type Bad = (i32) => Data;\n\
        type Step = (int) => int; type Other = (int) => bool;\n\
        pub fn run(f: {ty}) {{}}"
      ),
    )
    .unwrap();
    fail(
      &["check", "-t", "extension", "sample.goo"],
      "cannot expose parameter 1",
    );
  }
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
