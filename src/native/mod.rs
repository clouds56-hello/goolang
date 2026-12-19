//! Native compilation through the Clang/LLVM toolchain.
mod emit;
mod numeric;
mod ops;
mod python;

use crate::{
  ir::{Function, Inst, Op, Program, Reg},
  types::Ty,
};
use std::{env, fmt::Write, fs, process::Command};

#[cfg(all(target_os = "linux", target_endian = "little"))]
static RUNTIME: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/runtime/native.a"));
#[cfg(not(all(target_os = "linux", target_endian = "little")))]
static RUNTIME: &[u8] = &[];

pub fn check_host() -> Result<(), String> {
  if !cfg!(all(target_os = "linux", target_endian = "little")) {
    return Err("the native target currently requires a little-endian Linux host".into());
  }
  Ok(())
}

pub fn check_target(program: &Program) -> Result<(), String> {
  check_host()?;
  if program.python_imports.is_some() && program.entry.is_none() {
    return Err(
      "a native C library cannot import Python. Use --target python for a Python library or supply a main function.".into(),
    );
  }
  Ok(())
}

pub fn emit(program: &Program) -> Result<Vec<u8>, String> {
  fs::read(compile(program)?).map_err(|e| format!("cannot read native output: {e}"))
}

/// Keep the linker's output alive until the caller finishes executing it.
/// Copying the file through a writable descriptor in the driver can cause
/// ETXTBSY if another thread forks before that descriptor closes.
pub fn compile(program: &Program) -> Result<tempfile::TempPath, String> {
  link(program, false)
}

pub fn compile_tests(suite: &crate::TestSuite) -> Result<tempfile::TempPath, String> {
  link(&suite.program, true)
}

fn link(program: &Program, tests: bool) -> Result<tempfile::TempPath, String> {
  if tests {
    check_host()?;
  } else {
    check_target(program)?;
  }
  let work = tempfile::tempdir().map_err(|e| e.to_string())?;
  let dir = work.path();
  let unit = emit::source(program, tests);
  fs::write(dir.join("module.c"), unit).map_err(|e| e.to_string())?;
  fs::write(dir.join("runtime.a"), RUNTIME).map_err(|e| e.to_string())?;
  let clang = env::var_os("GOO_CLANG").unwrap_or_else(|| "clang".into());
  let mut command = Command::new(&clang);
  command.args([
    "-std=c11",
    "-O3",
    "-ffp-contract=off",
    "-ffunction-sections",
    "-fdata-sections",
  ]);
  if !tests && program.entry.is_none() {
    // Bind a shared library to its own collector even when the host has
    // already loaded another Goo library with global symbol visibility.
    let exports = dir.join("exports.map");
    fs::write(&exports, "{ global: goo_*; local: *; };").map_err(|e| e.to_string())?;
    command
      .args([
        "-fPIC",
        "-shared",
        "-Wl,-Bsymbolic-functions",
        "-Wl,-u,goo_alloc",
      ])
      .args(["-Xlinker", "--version-script", "-Xlinker"])
      .arg(exports);
  }
  let artifact = tempfile::NamedTempFile::new()
    .map_err(|e| e.to_string())?
    .into_temp_path();
  command.arg(dir.join("module.c")).arg(dir.join("runtime.a"));
  if program.python_imports.is_some() {
    python::configure(&mut command)?;
  }
  let output = command
    .args(["-Wl,--gc-sections", "-Wl,-s", "-lm", "-lpthread", "-ldl", "-o"])
    .arg(&artifact)
    .output()
    .map_err(|error| format!("cannot launch Clang {clang:?} for native compilation: {error}. Install Clang or set GOO_CLANG."))?;
  if !output.status.success() {
    return Err(format!(
      "native compilation failed ({}):\n{}",
      output.status,
      String::from_utf8_lossy(&output.stderr)
    ));
  }
  Ok(artifact)
}
