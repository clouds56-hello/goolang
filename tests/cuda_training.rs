//! Hardware-only checks for model training and cross-target recovery.
#![cfg(all(target_os = "linux", target_endian = "little"))]

use goolang::{Package, native, python};
use std::{fs, process::Command};
use tempfile::tempdir;

mod support;

#[test]
#[ignore = "requires a CUDA device, PyTorch, Clang and matching CPython headers"]
fn eager_training_and_restart() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  fs::create_dir(root.join("ext")).unwrap();
  let version = support::python_version().parse().unwrap();
  for name in ["byte_lm", "causal_epoch"] {
    let package = Package::load(format!("workloads/{name}")).unwrap();
    let program = package
      .check()
      .unwrap_or_else(|err| panic!("{}", package.render(&err)));
    fs::write(
      root.join(format!("{name}.pyc")),
      python::emit_for(&program, version).unwrap(),
    )
    .unwrap();
    fs::write(
      root.join("ext").join(format!("{name}.so")),
      native::emit_extension(&program, name).unwrap(),
    )
    .unwrap();
    if name == "byte_lm" {
      let native = native::compile(&program).unwrap();
      fs::copy(native, root.join("trainer")).unwrap();
    }
  }
  let status = Command::new(python::interpreter())
    .env("CUBLAS_WORKSPACE_CONFIG", ":4096:8")
    .args(["-I", "-u", "tests/cuda_training.py"])
    .arg(root)
    .status()
    .unwrap();
  assert!(status.success());
}
