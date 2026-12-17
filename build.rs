//! Compile the managed runtime once, while building goo. The resulting
//! compiler contains the module and never needs Cargo to compile a package.

use std::{env, path::PathBuf, process::Command};

fn main() {
  for input in [
    "Cargo.toml",
    "Cargo.lock",
    "runtime/Cargo.toml",
    "runtime/build.rs",
    "runtime/data",
    "runtime/src",
  ] {
    println!("cargo:rerun-if-changed={input}");
  }
  let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("runtime");
  let root = env::var("CARGO_MANIFEST_DIR").unwrap();
  let cargo = env::var_os("CARGO").unwrap();
  // Panic location strings can otherwise include paths from the developer's
  // machine even when the Wasm symbol table has been stripped.
  let mut flags = Vec::new();
  for (key, alias) in [
    ("HOME", "~"),
    ("USERPROFILE", "~"),
    ("CARGO_HOME", "cargo"),
    ("RUSTUP_HOME", "rustup"),
  ] {
    if let Ok(path) = env::var(key) {
      flags.push(format!("--remap-path-prefix={path}={alias}"));
    }
  }
  flags.push(format!("--remap-path-prefix={root}=."));
  let flags = flags.join("\x1f");
  // The linker selects the smallest runtime that supports the package.
  for (file, features) in [
    ("core.wasm", ""),
    ("values.wasm", "primitives"),
    ("unicode.wasm", "unicode"),
  ] {
    let status = Command::new(&cargo)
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
        "--features",
        features,
        "--target-dir",
      ])
      .arg(&output)
      .env("CARGO_ENCODED_RUSTFLAGS", &flags)
      .status()
      .expect("failed to start the runtime build");
    assert!(
      status.success(),
      "could not build {file} for wasm32-unknown-unknown ({status}). See the compiler errors above. \
      If the target is missing, run `rustup target add wasm32-unknown-unknown`."
    );
    std::fs::copy(
      output.join("wasm32-unknown-unknown/runtime/goo_runtime.wasm"),
      output.join(file),
    )
    .expect("failed to embed the Goolang runtime");
  }
}
