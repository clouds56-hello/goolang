//! Native compilation through the Clang/LLVM toolchain.
mod bindings;
mod emit;
mod exceptions;
mod extension;
mod kernels;
mod numeric;
mod ops;
mod python;

use crate::{
  ir::{Function, Inst, Op, Program, Reg},
  types::Ty,
};
use std::{env, fmt::Write, fs, process::Command};

pub(crate) use emit::symbol;
pub use extension::check_extension;
pub use kernels::{check_ptx, emit_ptx};

#[derive(Clone, Copy)]
enum Mode<'a> {
  Normal,
  Tests,
  Extension {
    module: &'a str,
    ptx: Option<&'a [u8]>,
    version: Option<crate::python::Version>,
  },
}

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
  check_tests(program)?;
  if program.python_imports.is_some() && program.entry.is_none() {
    if let Some(name) = &program.unannotated_function {
      return Err(format!(
        "The unannotated parameters of `{name}` require Python. Use --target extension for a native Python module or add portable types for a C library."
      ));
    }
    return Err(
      "a native C library cannot import Python. Use --target extension or --target python for a Python library, or supply a main function.".into(),
    );
  }
  Ok(())
}

pub fn check_tests(program: &Program) -> Result<(), String> {
  check_host()?;
  program.check_standalone(crate::syntax::FunctionTarget::Native)
}

pub fn emit(program: &Program) -> Result<Vec<u8>, String> {
  fs::read(compile(program)?).map_err(|e| format!("cannot read native output: {e}"))
}

pub fn emit_extension(program: &Program, module: &str) -> Result<Vec<u8>, String> {
  extension_binary(program, module, false, None)
}

pub fn emit_cuda_extension(program: &Program, module: &str) -> Result<Vec<u8>, String> {
  extension_binary(program, module, true, None)
}

/// Build an extension for a specific release ABI. Reject incompatible
/// development headers before producing a versioned distribution.
pub fn emit_extension_for(
  program: &Program,
  module: &str,
  version: crate::python::Version,
  cuda: bool,
) -> Result<Vec<u8>, String> {
  extension_binary(program, module, cuda, Some(version))
}

fn extension_binary(
  program: &Program,
  module: &str,
  cuda: bool,
  version: Option<crate::python::Version>,
) -> Result<Vec<u8>, String> {
  if !crate::package::valid_package_name(module) || module.contains('-') {
    return Err(format!(
      "invalid Python extension name {module:?}. Use an ASCII identifier before the first dot."
    ));
  }
  check_extension(program)?;
  let ptx = cuda.then(|| emit_ptx(program)).transpose()?;
  let path = link(
    program,
    Mode::Extension {
      module,
      ptx: ptx.as_deref(),
      version,
    },
  )?;
  fs::read(path).map_err(|e| format!("cannot read Python extension: {e}"))
}

/// Keep the linker's output alive until the caller finishes executing it.
/// Copying the file through a writable descriptor in the driver can cause
/// ETXTBSY if another thread forks before that descriptor closes.
pub fn compile(program: &Program) -> Result<tempfile::TempPath, String> {
  link(&crate::link::full_arity(program), Mode::Normal)
}

pub fn compile_tests(suite: &crate::TestSuite) -> Result<tempfile::TempPath, String> {
  link(&suite.program, Mode::Tests)
}

fn link(program: &Program, mode: Mode<'_>) -> Result<tempfile::TempPath, String> {
  match mode {
    Mode::Tests => check_tests(program)?,
    Mode::Normal => check_target(program)?,
    Mode::Extension { .. } => (),
  }
  let work = tempfile::tempdir().map_err(|e| e.to_string())?;
  let dir = work.path();
  let unit = emit::source(program, mode)?;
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
  let extension = matches!(mode, Mode::Extension { .. });
  if extension || matches!(mode, Mode::Normal) && program.entry.is_none() {
    // Bind a shared library to its own collector even when the host has
    // already loaded another Goo library with global symbol visibility.
    let exports = dir.join("exports.map");
    let symbols = if extension { "PyInit_*" } else { "goo_*" };
    fs::write(&exports, format!("{{ global: {symbols}; local: *; }};"))
      .map_err(|e| e.to_string())?;
    if extension {
      command.arg("-DGOO_EXTENSION");
    } else {
      command.arg("-Wl,-u,goo_alloc");
    }
    command
      .args(["-fPIC", "-shared", "-Wl,-Bsymbolic-functions"])
      .args(["-Xlinker", "--version-script", "-Xlinker"])
      .arg(exports);
  }
  let artifact = tempfile::NamedTempFile::new()
    .map_err(|e| e.to_string())?
    .into_temp_path();
  command.arg(dir.join("module.c")).arg(dir.join("runtime.a"));
  bindings::configure(&mut command, program, dir)?;
  if extension || program.python_imports.is_some() {
    python::configure(&mut command, extension)?;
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
