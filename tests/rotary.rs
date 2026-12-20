//! A Goo model and Goo training loop with an independent PyTorch oracle.
use goolang::python;
use std::{env, path::Path, process::Command};
use tempfile::tempdir;

mod support;
#[path = "support/training.rs"]
mod training;

#[test]
#[ignore = "requires PyTorch on CPU or an optional CUDA device"]
fn rotary_decoder() {
  let cuda = match env::var("GOO_DEVICE").as_deref() {
    Ok("cuda") => true,
    Ok("cpu") | Err(_) => false,
    _ => panic!("set GOO_DEVICE=cpu or cuda"),
  };
  let dir = tempdir().unwrap();
  let root = dir.path();
  let ext = root.join("ext");
  let native = cfg!(all(target_os = "linux", target_endian = "little"))
    && env::var_os("GOO_TEST_NATIVE").is_some();
  training::module(root, "rotary_lm", native);
  training::module(root, "causal_epoch", native);
  let run = |modules: &Path, save: Option<&str>, load: Option<&str>| {
    let mut cmd = Command::new(python::interpreter());
    cmd
      .args(["-I", "-u", "tests/rotary_decoder.py"])
      .arg(modules);
    if cuda {
      cmd.arg("--cuda").env("CUBLAS_WORKSPACE_CONFIG", ":4096:8");
    } else {
      cmd.env("CUDA_VISIBLE_DEVICES", "");
    }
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
