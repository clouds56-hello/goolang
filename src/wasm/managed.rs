//! Link the embedded runtime ahead of the compiler's generated functions.
//! The only external function is optional WASI output. Its presence shifts
//! function indices in both the runtime code and the indirect call table.

use std::{collections::BTreeMap, convert::Infallible, error::Error, sync::OnceLock};
use wasm_encoder::{
  reencode::{self, Reencode},
  *,
};
use wasmparser::{Parser, Payload};

const CORE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/runtime/core.wasm"));
const VALUES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/runtime/values.wasm"));
const UNICODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/runtime/unicode.wasm"));

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Variant {
  Core,
  Values,
  Unicode,
}

#[derive(Clone, Default)]
pub(super) struct Runtime {
  pub types: TypeSection,
  pub functions: FunctionSection,
  pub globals: GlobalSection,
  pub code: CodeSection,
  pub elements: ElementSection,
  pub data: DataSection,
  pub data_count: bool,
  pub table_size: u32,
  pub pages: u64,
  pub symbols: BTreeMap<String, u32>,
}

struct Relocate(u32);

impl Reencode for Relocate {
  type Error = Infallible;

  fn function_index(&mut self, func: u32) -> Result<u32, reencode::Error<Self::Error>> {
    Ok(func + self.0)
  }
}

pub(super) fn runtime(wasi: bool, variant: Variant) -> Result<Runtime, String> {
  static CACHE: [OnceLock<Result<Runtime, String>>; 6] = [const { OnceLock::new() }; 6];
  CACHE[usize::from(wasi) + 2 * variant as usize]
    .get_or_init(|| {
      link(wasi, variant).map_err(|e| format!("cannot link the Goolang runtime: {e}"))
    })
    .clone()
}

fn link(wasi: bool, variant: Variant) -> Result<Runtime, Box<dyn Error>> {
  let mut result = Runtime::default();
  let mut relocate = Relocate(u32::from(wasi));
  let module = match variant {
    Variant::Core => CORE,
    Variant::Values => VALUES,
    Variant::Unicode => UNICODE,
  };
  for payload in Parser::new(0).parse_all(module) {
    match payload? {
      Payload::TypeSection(reader) => relocate.parse_type_section(&mut result.types, reader)?,
      Payload::ImportSection(reader) => {
        // Materialize the runtime's load intrinsic as the first internal
        // function. This preserves the indices of all following functions
        // and leaves the finished module independent of a numeric host.
        for import in reader.into_imports() {
          let import = import?;
          let ("goo", "goo_read_word", wasmparser::TypeRef::Func(ty)) =
            (import.module, import.name, import.ty)
          else {
            return Err("unexpected embedded runtime import".into());
          };
          let mut body = Function::new([]);
          body.instructions().local_get(0).i32_load(super::WORD).end();
          result.functions.function(ty);
          result.code.function(&body);
        }
      }
      Payload::FunctionSection(reader) => {
        relocate.parse_function_section(&mut result.functions, reader)?
      }
      Payload::GlobalSection(reader) => {
        relocate.parse_global_section(&mut result.globals, reader)?
      }
      Payload::ElementSection(reader) => {
        relocate.parse_element_section(&mut result.elements, reader)?
      }
      Payload::DataSection(reader) => relocate.parse_data_section(&mut result.data, reader)?,
      Payload::DataCountSection { .. } => result.data_count = true,
      Payload::CodeSectionEntry(body) => relocate.parse_function_body(&mut result.code, body)?,
      Payload::ExportSection(reader) => {
        for export in reader {
          let export = export?;
          if export.kind == wasmparser::ExternalKind::Func {
            result
              .symbols
              .insert(export.name.into(), relocate.function_index(export.index)?);
          }
        }
      }
      Payload::TableSection(reader) if reader.count() == 1 => {
        let table = reader.into_iter().next().unwrap()?.ty;
        result.table_size = table.initial.try_into()?;
      }
      Payload::MemorySection(reader) if reader.count() == 1 => {
        result.pages = reader.into_iter().next().unwrap()?.initial;
      }
      Payload::Version { .. }
      | Payload::End(_)
      | Payload::CodeSectionStart { .. }
      | Payload::CustomSection(_) => {}
      _ => return Err("unsupported embedded runtime section".into()),
    }
  }
  for name in goo_runtime::HOST_FUNCTIONS.iter().chain(&[
    "gc_enter",
    "gc_leave",
    "gc_pin",
    "gc_atomic",
    "gc_object",
  ]) {
    if !result.symbols.contains_key(*name) {
      return Err(format!("missing function {name}").into());
    }
  }
  if variant != Variant::Core && !result.symbols.contains_key("gc_eval") {
    return Err("missing primitive evaluator".into());
  }
  Ok(result)
}

#[cfg(test)]
mod tests {
  #[test]
  fn runtime_variants_support_both_import_layouts() {
    use super::Variant::*;
    for variant in [Core, Values, Unicode] {
      for wasi in [false, true] {
        let module = super::runtime(wasi, variant).unwrap();
        assert_eq!(module.functions.len(), module.code.len());
        assert_eq!(module.symbols.contains_key("gc_eval"), variant != Core);
      }
    }
  }
}
