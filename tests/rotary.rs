//! A Goo model and Goo training loop with an independent PyTorch oracle.
use goolang::python;
use std::{env, path::Path, process::Command};
use tempfile::tempdir;

mod support;
#[path = "support/training.rs"]
mod training;

fn native_enabled() -> bool {
  cfg!(all(target_os = "linux", target_endian = "little"))
    && env::var_os("GOO_TEST_NATIVE").is_some()
}

fn client(script: &str, modules: &Path) -> Command {
  let cuda = match env::var("GOO_DEVICE").as_deref() {
    Ok("cuda") => true,
    Ok("cpu") | Err(_) => false,
    _ => panic!("set GOO_DEVICE=cpu or cuda"),
  };
  let mut cmd = Command::new(python::interpreter());
  cmd.args(["-I", "-u", script]).arg(modules);
  if cuda {
    cmd.arg("--cuda").env("CUBLAS_WORKSPACE_CONFIG", ":4096:8");
  } else {
    cmd.env("CUDA_VISIBLE_DEVICES", "");
  }
  cmd
}

#[test]
#[ignore = "requires PyTorch on CPU or an optional CUDA device"]
fn rotary_decoder() {
  let dir = tempdir().unwrap();
  let root = dir.path();
  let ext = root.join("ext");
  let native = native_enabled();
  training::module(root, "rotary_lm", native);
  training::module(root, "causal_epoch", native);
  let run = |modules: &Path, save: Option<&str>, load: Option<&str>| {
    let mut cmd = client("tests/rotary_decoder.py", modules);
    if let Some(file) = save {
      cmd.arg("--save").arg(root.join(file));
    }
    if let Some(file) = load {
      cmd.arg("--load").arg(root.join(file));
    }
    assert!(cmd.status().unwrap().success());
  };
  if native {
    run(root, Some("python.pt"), None);
    run(&ext, Some("native.pt"), Some("python.pt"));
    run(root, None, Some("native.pt"));
  } else {
    run(root, None, None);
  }
}

#[test]
#[ignore = "requires PyTorch on CPU or an optional CUDA device"]
fn rotary_training_command() {
  run_trainer(None);
}

#[test]
#[ignore = "requires PyTorch on CPU or an optional CUDA device"]
fn rotary_packed_ids() {
  run_trainer(Some("--packed"));
}

#[test]
#[ignore = "requires PyTorch on CPU or an optional CUDA device"]
fn rotary_initial_weights() {
  run_trainer(Some("--initial"));
}

#[test]
#[ignore = "requires PyTorch on CPU or an optional CUDA device"]
fn rotary_adapter_training() {
  run_trainer(Some("--adapters"));
}

#[test]
#[ignore = "requires PyTorch on CPU or an optional CUDA device"]
fn rotary_completion_pairs() {
  run_trainer(Some("--pairs"));
}

fn run_trainer(mode: Option<&str>) {
  let dir = tempdir().unwrap();
  let root = dir.path();
  training::module(root, "rotary_lm", false);
  let program = training::module(root, "rotary_train", false);
  if native_enabled() {
    let executable = goolang::native::compile(&program).unwrap();
    std::fs::copy(executable, root.join("trainer")).unwrap();
  }
  let mut cmd = client("tests/rotary_training.py", root);
  if let Some(flag) = mode {
    cmd.arg(flag);
  }
  assert!(cmd.status().unwrap().success());
}
