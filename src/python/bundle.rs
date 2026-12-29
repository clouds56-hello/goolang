//! CPython owns the export wrappers and invokes one private entry per
//! selected function. Local runs can load private libraries in isolated
//! Python processes. Portable distributions import the destination's host.

use super::*;
use crate::{link::placement::Parts, native, syntax::FunctionTarget, wasm};
use goo_wasm_host::{Layout, Signature};

const NATIVE: &str = "_goo_native";
const NATIVE_SUFFIX: &str = ".native.so";
const WASM: &str = "_goo_wasm";

type Companion = (&'static str, &'static [u8]);

#[cfg(bundled_wasm_host)]
const LOCAL_HOST: Option<Companion> = Some((
  env!("GOO_WASM_SUFFIX"),
  include_bytes!(concat!(env!("OUT_DIR"), "/runtime/wasm_host")),
));
#[cfg(not(bundled_wasm_host))]
const LOCAL_HOST: Option<Companion> = None;

/// A CPython module and its private libraries. Append each suffix to
/// the complete module filename, including its `.pyc` extension.
pub struct Bundle {
  pub bytecode: Vec<u8>,
  pub companions: Vec<(&'static str, Vec<u8>)>,
  /// Runtime distributions required in addition to the package manifest.
  pub requirements: Vec<String>,
}

/// Compile a module, including its reachable native and Wasm functions.
pub fn bundle_for(program: &Program, version: Version) -> Result<Bundle> {
  bundle(Parts::new(program), version, None, LOCAL_HOST)
}

/// Keep the application wheel portable when it has no native functions.
/// A wheel with native code already targets this host and can ship Wasmi.
pub fn distribution_for(program: &Program, version: Version) -> Result<Bundle> {
  let parts = Parts::new(program);
  let host = distribution_host(&parts);
  bundle(parts, version, None, host)
}

pub(super) fn distribution_host(parts: &Parts<'_>) -> Option<Companion> {
  LOCAL_HOST.filter(|_| parts.native.is_some())
}

/// Compile a test dispatcher and the libraries used by the selected tests.
pub fn bundle_tests(suite: &crate::TestSuite, version: Version) -> Result<Bundle> {
  bundle(Parts::new(&suite.program), version, Some(suite), LOCAL_HOST)
}

fn bundle(
  parts: Parts<'_>,
  version: Version,
  tests: Option<&crate::TestSuite>,
  host: Option<Companion>,
) -> Result<Bundle> {
  let bytecode = emit_module(&parts, version, tests, host.map(|(suffix, _)| suffix), None)?;
  let mut companions = Vec::new();
  let mut requirements = Vec::new();
  if let Some(native) = &parts.native {
    companions.push((
      NATIVE_SUFFIX,
      native::emit_extension_for(native, NATIVE, version, false)?,
    ));
  }
  if parts.wasm.is_some() {
    if let Some((suffix, bytes)) = host {
      companions.push((suffix, bytes.to_vec()));
    } else {
      requirements.push(goo_wasm_host::REQUIREMENT.to_owned());
    }
  }
  Ok(Bundle {
    bytecode,
    companions,
    requirements,
  })
}

pub(super) fn single(
  program: &Program,
  version: Version,
  tests: Option<&crate::TestSuite>,
) -> Result<Vec<u8>> {
  let parts = Parts::new(program);
  if parts.native.is_some() {
    return Err("this Python module needs companion libraries. Use python::bundle_for or python::bundle_tests.".into());
  }
  emit_module(&parts, version, tests, None, None)
}

fn layout(ty: &Ty) -> Layout {
  match ty {
    Ty::NoneType => Layout::Unit,
    Ty::Bool => Layout::Bool,
    Ty::I32 => Layout::I32,
    Ty::Int => Layout::Int,
    Ty::Float => Layout::Float,
    Ty::Complex => Layout::Complex,
    Ty::Str => Layout::Str,
    Ty::Bytes => Layout::Bytes,
    Ty::List(t) => Layout::List(Box::new(layout(t))),
    Ty::Tuple(ts) => Layout::Tuple(ts.iter().map(layout).collect()),
    _ => unreachable!("checked Wasm boundary {ty}"),
  }
}

impl Builder {
  fn load_companion(&mut self, module: &str, suffix: &str, binding: &str) {
    self.require_import("importlib.util.spec_from_file_location");
    self.require_import("importlib.util.module_from_spec");
    self.callable(|m| m.load_name("$python.importlib.util.spec_from_file_location"));
    self.text(module);
    self.load_name("__file__");
    self.text(suffix);
    self.asm.op(BinaryOp, emit::ADD);
    self.asm.op(Call, 2);
    self.store_name("$spec");
    self.callable(|m| m.load_name("$python.importlib.util.module_from_spec"));
    self.load_name("$spec");
    self.asm.op(Call, 1);
    self.store_name(binding);
    self.callable(|m| {
      m.load_name("$spec");
      m.attr("loader");
      m.attr("exec_module");
    });
    self.load_name(binding);
    self.asm.op(Call, 1);
    self.asm.op(PopTop, 0);
  }

  pub(super) fn link_targets(
    &mut self,
    parts: &Parts<'_>,
    wasm_suffix: Option<&str>,
  ) -> Result<()> {
    if let Some(native) = &parts.native {
      self.load_companion(NATIVE, NATIVE_SUFFIX, "$native");
      for f in native.functions.iter().filter(|f| f.public) {
        self.load_name("$native");
        self.attr(&f.name);
        self.store_name(&format!("$native.{}", f.name));
      }
    }
    if let Some(guest) = &parts.wasm {
      let signatures: BTreeMap<_, _> = guest
        .functions
        .iter()
        .filter(|f| f.public)
        .map(|f| {
          (
            &f.name,
            Signature {
              params: f.params.iter().map(layout).collect(),
              result: layout(&f.result),
            },
          )
        })
        .collect();
      if let Some(suffix) = wasm_suffix {
        self.load_companion(WASM, suffix, "$wasm_host");
      } else {
        self.require_import(WASM);
        self.load_name(&format!("$python.{WASM}"));
        self.store_name("$wasm_host");
      }
      self.callable(|m| {
        m.load_name("$wasm_host");
        m.attr("Instance");
      });
      self.literal(Literal::Bytes(wasm::emit(guest)?));
      self.text(&serde_json::to_string(&signatures).map_err(|e| e.to_string())?);
      self.asm.op(Call, 2);
      self.store_name("$wasm");
    }
    Ok(())
  }

  pub(super) fn call_target(&mut self, target: FunctionTarget, id: usize, arity: u32) {
    match target {
      FunctionTarget::Native => self.global(&format!("$native.f{id}"), true),
      FunctionTarget::Wasm => {
        self.global("$wasm", true);
        self.text(&format!("f{id}"));
      }
    }
    // Register zero is the host closure environment. Package functions
    // have no captures, and the guest has its own calling convention.
    for arg in 1..=arity {
      self.load(arg);
    }
    match target {
      FunctionTarget::Native => self.asm.op(Call, arity),
      FunctionTarget::Wasm => {
        self.asm.op(BuildTuple, arity);
        self.asm.op(Call, 2);
      }
    }
    self.asm.op(ReturnValue, 0);
  }
}
