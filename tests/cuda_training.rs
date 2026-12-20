//! Hardware-only checks for model training and cross-target recovery.
#![cfg(all(target_os = "linux", target_endian = "little"))]

use goolang::{native, python};
use std::{fs, process::Command};
use tempfile::tempdir;

mod support;
#[path = "support/training.rs"]
mod training;

#[test]
#[ignore = "requires a CUDA device, PyTorch, Clang and matching CPython headers"]
fn eager_training_and_restart() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  training::module(root, "causal_epoch", true);
  let program = training::module(root, "byte_lm", true);
  let trainer = native::compile(&program).unwrap();
  fs::copy(trainer, root.join("trainer")).unwrap();
  let status = Command::new(python::interpreter())
    .env("CUBLAS_WORKSPACE_CONFIG", ":4096:8")
    .args(["-I", "-u", "tests/cuda_training.py"])
    .arg(root)
    .status()
    .unwrap();
  assert!(status.success());
}
