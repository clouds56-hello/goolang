//! In-memory compiler for the Goo site. Each worker owns one instance.

use base64::{Engine, engine::general_purpose::STANDARD};
use goolang::{
  Package, Span, hir, ir, python,
  tilelang::{Device, Framework},
  wasm,
};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, collections::BTreeMap};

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
pub extern "C" fn compile() -> usize {
  BUFFER.with_borrow_mut(|buf| {
    *buf = compile_source(buf).unwrap_or_else(|message| {
      serde_json::to_vec(&serde_json::json!({ "error": message })).unwrap()
    });
    buf.len()
  })
}

#[unsafe(no_mangle)]
pub extern "C" fn result() -> *const u8 {
  BUFFER.with_borrow(|buf| buf.as_ptr())
}

#[derive(Deserialize)]
struct Request {
  source: String,
  minor: u32,
  target: String,
}

#[derive(Serialize)]
struct TilePlan {
  source: Span,
  host: Option<usize>,
  listing: String,
  json: String,
}

#[derive(Serialize)]
struct Artifacts {
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  tile_plans: BTreeMap<String, TilePlan>,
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

fn compile_source(bytes: &[u8]) -> Result<Vec<u8>, String> {
  let Request {
    source,
    minor,
    target,
  } = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
  if source.len() > 32 * 1024 {
    return Err("The playground accepts up to 32 KiB of Goo source.".into());
  }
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
  // Match `goo tile` with its default shape, flags and dtype. A preview
  // selects a schedule without changing the module or running any kernel.
  let (framework, device) = match Framework::parse(&target) {
    Ok(framework) => (framework, None),
    Err(_) => (Framework::Cuda, Some(Device::parse(&target)?)),
  };
  let mut tile_plans = BTreeMap::new();
  let mut hosts = BTreeMap::new();
  if !program.tiles.is_empty() {
    for (index, function) in program.functions.iter().enumerate() {
      for inst in &function.body {
        if let ir::Inst::Set(_, ir::Op::TilePlan(key)) = inst {
          hosts.insert(key, index);
        }
      }
    }
  }
  for (name, kernel) in program.tiles.iter().chain(&program.tile_specializations) {
    let selection = kernel.select(framework, device)?;
    let mut plan = selection.plan();
    kernel.specialize_preview(&mut plan, None, None, &[], &[])?;
    plan["dtype"] = "float32".into();
    let preview = TilePlan {
      source: selection.source(),
      host: hosts.get(name).copied(),
      listing: selection.listing(),
      json: serde_json::to_string_pretty(&plan).unwrap(),
    };
    tile_plans.insert(name.clone(), preview);
  }
  let artifacts = Artifacts {
    tile_plans,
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
