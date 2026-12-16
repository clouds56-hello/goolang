//! Link the embedded runtime ahead of the compiler's generated functions.
//! The only external function is optional WASI output. Its presence shifts
//! function indices in both the runtime code and the indirect call table.

use std::{collections::BTreeMap, convert::Infallible, error::Error, sync::OnceLock};
use wasm_encoder::{
  reencode::{self, Reencode},
  *,
};
use wasmparser::{Parser, Payload};

const MODULE: &[u8] = include_bytes!(concat!(
  env!("OUT_DIR"),
  "/runtime/wasm32-unknown-unknown/runtime/goo_runtime.wasm"
));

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

pub(super) fn runtime(wasi: bool) -> Result<Runtime, String> {
  static CACHE: [OnceLock<Result<Runtime, String>>; 2] = [const { OnceLock::new() }; 2];
  CACHE[usize::from(wasi)]
    .get_or_init(|| link(wasi).map_err(|e| format!("cannot link the Goolang runtime: {e}")))
    .clone()
}

fn link(wasi: bool) -> Result<Runtime, Box<dyn Error>> {
  let mut result = Runtime::default();
  let mut relocate = Relocate(u32::from(wasi));
  for payload in Parser::new(0).parse_all(MODULE) {
    match payload? {
      Payload::TypeSection(reader) => relocate.parse_type_section(&mut result.types, reader)?,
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
  Ok(result)
}
