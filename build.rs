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
    "wasm_host/Cargo.toml",
    "wasm_host/src",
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
  // Select the smallest Wasm runtime needed by each package. The native
  // linker can discard unused sections of the embedded static archive.
  let native = env::var("TARGET").unwrap();
  let wasm = "wasm32-unknown-unknown";
  let mut builds = vec![
    ("core.wasm", "", wasm, "cdylib", "goo_runtime.wasm"),
    (
      "values.wasm",
      "primitives",
      wasm,
      "cdylib",
      "goo_runtime.wasm",
    ),
    (
      "unicode.wasm",
      "unicode",
      wasm,
      "cdylib",
      "goo_runtime.wasm",
    ),
  ];
  if env::var("CARGO_CFG_TARGET_OS").unwrap() == "linux"
    && env::var("CARGO_CFG_TARGET_ENDIAN").unwrap() == "little"
  {
    builds.push((
      "native.a",
      "native",
      &native,
      "staticlib",
      "libgoo_runtime.a",
    ));
    // Keep the Wasm engine out of portable compiler builds. The ABI3
    // extension needs no Python installation on the build machine. Its
    // optional dependencies are resolved against the same workspace lock.
    let status = Command::new(&cargo)
      .args([
        "rustc",
        "--locked",
        "--release",
        "--package",
        "goo-wasm-host",
        "--features",
        "extension",
        "--lib",
        "--crate-type",
        "cdylib",
        "--target",
        &native,
        "--target-dir",
      ])
      .arg(&output)
      .args(["--", "-Cstrip=symbols"])
      .env("PYO3_NO_PYTHON", "1")
      .env("PYO3_BUILD_EXTENSION_MODULE", "1")
      .env("CARGO_ENCODED_RUSTFLAGS", &flags)
      .status()
      .expect("failed to start the Wasm host build");
    assert!(status.success(), "could not build the Wasm host ({status})");
    std::fs::copy(
      output.join(&native).join("release/libgoo_wasm_host.so"),
      output.join("wasm_host.so"),
    )
    .expect("failed to embed the Wasm host");
  }
  for (file, features, target, kind, artifact) in builds {
    // Keep the portable modules small. Optimize the native static archive
    // for throughput so LLVM can vectorize bounded scans of input data.
    let profile = if target == wasm {
      "runtime"
    } else {
      "native-runtime"
    };
    let status = Command::new(&cargo)
      .args([
        "rustc",
        "--locked",
        "--offline",
        "--profile",
        profile,
        "--package",
        "goo-runtime",
        "--lib",
        "--target",
        target,
        "--crate-type",
        kind,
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
      "could not build {file} for {target} ({status}). See the compiler errors above. \
      If the target is missing, run `rustup target add {target}`."
    );
    std::fs::copy(
      output.join(target).join(profile).join(artifact),
      output.join(file),
    )
    .expect("failed to embed the Goolang runtime");
  }
}
