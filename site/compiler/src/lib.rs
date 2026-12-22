//! In-memory compiler for the Goo site. Each worker owns one instance.

use base64::{Engine, engine::general_purpose::STANDARD};
use goolang::{Package, hir, python, wasm};
use serde::Serialize;
use std::cell::RefCell;

thread_local! {
  static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

// Only the worker writes into the buffer. No borrowed data or pointers
// supplied by JavaScript survive a call.
#[unsafe(no_mangle)]
pub extern "C" fn prepare(len: usize) -> *mut u8 {
  BUFFER.with_borrow_mut(|buf| {
    buf.resize(len, 0);
    buf.as_mut_ptr()
  })
}

#[unsafe(no_mangle)]
pub extern "C" fn compile(minor: u32) -> usize {
  BUFFER.with_borrow_mut(|buf| {
    *buf = compile_source(buf, minor).unwrap_or_else(|message| {
      serde_json::to_vec(&serde_json::json!({ "error": message })).unwrap()
    });
    buf.len()
  })
}

#[unsafe(no_mangle)]
pub extern "C" fn result() -> *const u8 {
  BUFFER.with_borrow(|buf| buf.as_ptr())
}

#[derive(Serialize)]
struct Artifacts {
  hir: hir::Program,
  mir: Vec<String>,
  mir_json: String,
  // Preserve exact integer constants and float bit patterns when the
  // browser offers the raw JSON for download.
  ir_json: String,
  bytecode: Vec<python::FunctionListing>,
  pyc: Option<String>,
  wasm: Option<String>,
  python_error: Option<String>,
  wasm_error: Option<String>,
}

fn compile_source(bytes: &[u8], minor: u32) -> Result<Vec<u8>, String> {
  if bytes.len() > 32 * 1024 {
    return Err("The playground accepts up to 32 KiB of Goo source.".into());
  }
  let source = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
  let pkg = Package::single(source);
  let (program, hir, mir) = pkg.check_with_mir().map_err(|e| pkg.render(&e))?;
  let version = format!("3.{minor}").parse()?;
  // A Python package can be checked and inspected even when it cannot run
  // in the browser. Likewise a portable program can have a non-Python ABI.
  let (pyc, bytecode, python_error) = match python::inspect(&program, version) {
    Ok((data, code)) => (Some(STANDARD.encode(data)), code, None),
    Err(error) => (None, Vec::new(), Some(error)),
  };
  let (wasm, wasm_error) = match wasm::emit(&program) {
    Ok(data) => (Some(STANDARD.encode(data)), None),
    Err(error) => (None, Some(error)),
  };
  let artifacts = Artifacts {
    hir,
    mir: (0..mir.functions.len()).map(|id| mir.listing(id)).collect(),
    mir_json: serde_json::to_string_pretty(&mir).map_err(|e| e.to_string())?,
    ir_json: serde_json::to_string_pretty(&program).map_err(|e| e.to_string())?,
    bytecode,
    pyc,
    wasm,
    python_error,
    wasm_error,
  };
  serde_json::to_vec(&artifacts).map_err(|e| e.to_string())
}
