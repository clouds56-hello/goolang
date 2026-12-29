//! Compile the managed runtime once, while building goo. The resulting
//! compiler contains the module and never needs Cargo to compile a package.

use std::{
  env,
  ffi::OsStr,
  path::{Path, PathBuf},
  process::Command,
};

// A Python-hosted Wasm function uses an independent PyO3 extension. The
// compiler can still emit portable bytecode without a local interpreter.
fn build_wasm_host(cargo: &OsStr, output: &Path, flags: &str, target: &str, os: &str) {
  println!("cargo:rustc-check-cfg=cfg(bundled_wasm_host)");
  let suffix = match os {
    "windows" => ".wasm.pyd",
    "linux" | "macos" | "freebsd" | "openbsd" | "netbsd" | "dragonfly" => ".wasm.so",
    _ => return,
  };
  // A static target (e.g. Linux musl) can produce a working compiler
  // without supporting shared libraries. Ask rustc for the actual name.
  let probe = Command::new(env::var_os("RUSTC").unwrap())
    .args([
      "--print=file-names",
      "--crate-name=goo_wasm_host",
      "--crate-type=cdylib",
      "--target",
      target,
      "-",
    ])
    .output()
    .expect("failed to query Wasm host library support");
  assert!(
    probe.status.success(),
    "could not query shared library support for {target}: {}",
    String::from_utf8_lossy(&probe.stderr)
  );
  let library = std::str::from_utf8(&probe.stdout).unwrap().trim();
  if library.is_empty() {
    return;
  }
  let mut command = Command::new(cargo);
  command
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
      target,
      "--target-dir",
    ])
    .arg(output)
    .args(["--", "-Cstrip=symbols"])
    .env("PYO3_NO_PYTHON", "1")
    .env("PYO3_BUILD_EXTENSION_MODULE", "1")
    .env("CARGO_ENCODED_RUSTFLAGS", flags);
  if os == "macos" {
    // Resolve CPython symbols from the interpreter on import.
    command.args(["-Clink-arg=-undefined", "-Clink-arg=dynamic_lookup"]);
  }
  let status = command
    .status()
    .expect("failed to start the Wasm host build");
  assert!(status.success(), "could not build the Wasm host ({status})");
  std::fs::copy(
    output.join(target).join("release").join(library),
    output.join("wasm_host"),
  )
  .expect("failed to embed the Wasm host");
  println!("cargo:rustc-cfg=bundled_wasm_host");
  println!("cargo:rustc-env=GOO_WASM_SUFFIX={suffix}");
}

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
  let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
  build_wasm_host(&cargo, &output, &flags, &native, &os);
  println!("cargo:rustc-check-cfg=cfg(bundled_native_runtime)");
  println!("cargo:rustc-check-cfg=cfg(local_native_wheel)");
  if os == "linux" {
    println!("cargo:rustc-cfg=bundled_native_runtime");
    // Only use a wheel tag when Rust's architecture name matches the
    // destination's Python platform spelling, including its byte order.
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let endian = env::var("CARGO_CFG_TARGET_ENDIAN").unwrap();
    if matches!(
      (arch.as_str(), endian.as_str()),
      ("x86_64" | "aarch64", "little") | ("s390x", "big")
    ) {
      println!("cargo:rustc-cfg=local_native_wheel");
    }
    builds.push((
      "native.a",
      "native",
      &native,
      "staticlib",
      "libgoo_runtime.a",
    ));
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
