//! Compile the managed runtime once, while building goo. The resulting
//! compiler contains the module and never needs Cargo to compile a package.

use std::{env, path::PathBuf, process::Command};

fn main() {
  for input in [
    "Cargo.toml",
    "Cargo.lock",
    "runtime/Cargo.toml",
    "runtime/src",
  ] {
    println!("cargo:rerun-if-changed={input}");
  }
  let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("runtime");
  let root = env::var("CARGO_MANIFEST_DIR").unwrap();
  let cargo = env::var_os("CARGO").unwrap();
  let status = Command::new(cargo)
    .args([
      "rustc",
      "--locked",
      "--offline",
      "--profile",
      "runtime",
      "--package",
      "goo-runtime",
      "--lib",
      "--target",
      "wasm32-unknown-unknown",
      "--crate-type",
      "cdylib",
      "--target-dir",
    ])
    .arg(&output)
    .env(
      "CARGO_ENCODED_RUSTFLAGS",
      format!("--remap-path-prefix={root}=."),
    )
    .status()
    .expect("failed to start the runtime build");
  assert!(
    status.success(),
    "could not build the Goolang runtime. Install the wasm32-unknown-unknown Rust target with rustup target add wasm32-unknown-unknown"
  );
}
