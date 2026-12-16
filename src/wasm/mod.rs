//! Emit a self-contained wasm32 module. Only output requires a WASI import.

mod code;
mod managed;
mod runtime;

use crate::{
  ir::{Inst, Op, Program},
  resolve::Constant,
  types::Ty,
};
use runtime::{Helper, MAX_PAGES};
use std::collections::{BTreeMap, BTreeSet};
use wasm_encoder::*;

const WORD: MemArg = MemArg {
  offset: 0,
  align: 2,
  memory_index: 0,
};
const BYTE: MemArg = MemArg { align: 0, ..WORD };

// Keep the type section within the limits accepted by both JS engines.
// Reserve the first parameter for the environment. Wide internal calls
// pass a pointer to their arguments in a second word.
const DIRECT_ARGS: usize = 999;

fn internal_arity(arguments: usize) -> usize {
  if arguments > DIRECT_ARGS {
    2
  } else {
    arguments + 1
  }
}

#[derive(Default)]
struct Layout {
  data: Vec<u8>,
  literals: BTreeMap<String, i32>,
  helpers: BTreeMap<Helper, u32>,
  first_user: u32,
  indirect: bool,
  table_base: u32,
  static_start: i32,
  runtime: BTreeMap<String, u32>,
}

impl Layout {
  fn new(program: &Program) -> Result<(Self, managed::Runtime), String> {
    let mut layout = Self::default();
    let mut needed = BTreeSet::new();
    for value in program.constants.values() {
      if let Constant::Str(s) = value {
        layout.intern(s);
      }
    }
    for func in &program.functions {
      layout.scan(&func.body, &mut needed);
    }
    if needed.contains(&Helper::StrIndex) {
      needed.insert(Helper::Scalar);
    }
    if needed.contains(&Helper::StrLength) || needed.contains(&Helper::Scalar) {
      needed.insert(Helper::Width);
    }
    // Function index zero is reserved for fd_write when present.
    let wasi = needed.contains(&Helper::Write);
    let mut runtime = managed::runtime(wasi, false)?;
    let mut index = u32::from(wasi) + runtime.functions.len();
    // Rust's allocator owns the original memory and any pages it grows.
    // Reserve extra pages between the two for immutable package literals.
    if runtime.pages + (layout.data.len() as u64).div_ceil(65536) > MAX_PAGES {
      return Err("WebAssembly static data exceeds the memory limit".into());
    }
    layout.static_start = (runtime.pages * 65536) as i32;
    for offset in layout.literals.values_mut() {
      *offset += layout.static_start;
    }
    layout.table_base = runtime.table_size;
    layout.runtime = std::mem::take(&mut runtime.symbols);
    for helper in needed {
      layout.helpers.insert(helper, index);
      index += 1;
    }
    layout.first_user = index;
    Ok((layout, runtime))
  }

  fn intern(&mut self, s: &str) {
    if !self.literals.contains_key(s) {
      self.literals.insert(s.to_owned(), self.data.len() as i32);
      self.data.extend((s.len() as u32).to_le_bytes());
      self.data.extend_from_slice(s.as_bytes());
      self.data.resize(self.data.len().next_multiple_of(4), 0);
    }
  }

  fn scan(&mut self, code: &[Inst], needed: &mut BTreeSet<Helper>) {
    for inst in code {
      let helper = match inst {
        Inst::If(_, yes, no) => {
          self.scan(yes, needed);
          self.scan(no, needed);
          continue;
        }
        Inst::Loop(body) => {
          self.scan(body, needed);
          continue;
        }
        Inst::Write(_) => Helper::Write,
        Inst::Push(..) => Helper::Push,
        Inst::Set(_, op) => match op {
          Op::Invoke(..) => {
            self.indirect = true;
            continue;
          }
          Op::Str(s) => {
            self.intern(s);
            continue;
          }
          Op::ListWithCapacity(_) => Helper::List,
          Op::Index(..) => Helper::Index,
          Op::StrEqual(..) => Helper::Equal,
          Op::StrLength(_) => Helper::StrLength,
          Op::StrIndex(..) => Helper::StrIndex,
          Op::ReadScalar(..) => Helper::Scalar,
          Op::IntToStr(_) => Helper::ToStr,
          Op::Concat(..) => Helper::Concat,
          _ => continue,
        },
        _ => continue,
      };
      needed.insert(helper);
    }
  }

  fn user(&self, id: usize) -> u32 {
    self.first_user + id as u32
  }
}

#[derive(Default)]
struct Types {
  section: TypeSection,
  ids: BTreeMap<(usize, bool), u32>,
}

impl Types {
  fn id(&mut self, inputs: usize, returns: bool) -> u32 {
    *self.ids.entry((inputs, returns)).or_insert_with(|| {
      let id = self.section.len();
      self
        .section
        .ty()
        .function(vec![ValType::I32; inputs], returns.then_some(ValType::I32));
      id
    })
  }
}

#[derive(Default)]
struct ModuleBuilder {
  types: Types,
  functions: FunctionSection,
  imports: ImportSection,
  exports: ExportSection,
  names: NameMap,
  code: CodeSection,
}

impl ModuleBuilder {
  fn add(&mut self, name: &str, arity: usize, returns: bool, body: Function) -> u32 {
    let index = self.imports.len() + self.functions.len();
    self.names.append(index, name);
    self.functions.function(self.types.id(arity, returns));
    self.code.function(&body);
    index
  }

  fn wrapper(&mut self, name: &str, target: u32, params: &[Ty], result: &Ty, pin: u32) {
    let returns = *result != Ty::Unit;
    let mut body = Function::new([]);
    let mut w = body.instructions();
    w.i32_const(0); // Empty closure environment for a package function.
    for (i, ty) in params.iter().enumerate() {
      w.local_get(i as u32);
      if *ty == Ty::Bool {
        w.i32_eqz().i32_eqz();
      }
    }
    w.call(target);
    if !returns {
      w.drop();
    } else if !matches!(result, Ty::I32 | Ty::Bool) {
      w.call(pin);
    }
    w.end();
    let index = self.add(name, params.len(), returns, body);
    self.exports.export(name, ExportKind::Func, index);
  }
}

pub fn emit(program: &Program) -> Result<Vec<u8>, String> {
  for function in &program.functions {
    if function.public && function.params.len() > DIRECT_ARGS {
      return Err(format!(
        "WebAssembly export `{}` exceeds {DIRECT_ARGS} parameters. Group arguments into a struct.",
        function.name
      ));
    }
    if function.locals >= 50_000 {
      return Err(format!(
        "WebAssembly function `{}` requires too many simultaneous locals. Split it into smaller functions.",
        function.name
      ));
    }
  }
  let (layout, runtime) = Layout::new(program)?;
  let mut b = ModuleBuilder {
    types: Types {
      section: runtime.types,
      ..Types::default()
    },
    functions: runtime.functions,
    code: runtime.code,
    ..ModuleBuilder::default()
  };
  if layout.helpers.contains_key(&Helper::Write) {
    b.imports.import(
      "wasi_snapshot_preview1",
      "fd_write",
      EntityType::Function(b.types.id(4, true)),
    );
    b.names.append(0, "fd_write");
  }
  for (&helper, &id) in &layout.helpers {
    let index = b.add(
      &format!("goo::{helper:?}"),
      helper.arity(),
      helper.returns(),
      helper.body(
        &layout.helpers,
        layout.runtime["gc_atomic"],
        layout.runtime["gc_object"],
      ),
    );
    debug_assert_eq!(index, id);
  }
  for (id, func) in program.functions.iter().enumerate() {
    let body = code::function(func, &layout, &mut b.types);
    let index = b.add(&func.name, internal_arity(func.params.len()), true, body);
    debug_assert_eq!(index, layout.user(id));
  }
  for (id, func) in program.functions.iter().enumerate() {
    if func.public || Some(id) == program.entry {
      b.wrapper(
        &func.name,
        layout.user(id),
        &func.params,
        &func.result,
        layout.runtime["gc_pin"],
      );
    }
  }
  if let Some(entry) = program.entry {
    b.wrapper(
      "_start",
      layout.user(entry),
      &[],
      &Ty::Unit,
      layout.runtime["gc_pin"],
    );
  }
  for &name in goo_runtime::HOST_FUNCTIONS {
    b.exports
      .export(name, ExportKind::Func, layout.runtime[name]);
  }
  b.exports.export("memory", ExportKind::Memory, 0);

  let mut module = Module::new();
  module.section(&b.types.section);
  if !b.imports.is_empty() {
    module.section(&b.imports);
  }
  module.section(&b.functions);
  let mut elements = runtime.elements;
  if layout.indirect || layout.table_base != 0 {
    let len = u64::from(layout.table_base)
      + if layout.indirect {
        program.functions.len() as u64
      } else {
        0
      };
    let mut tables = TableSection::new();
    tables.table(TableType {
      element_type: RefType::FUNCREF,
      minimum: len,
      maximum: Some(len),
      table64: false,
      shared: false,
    });
    module.section(&tables);
  }
  if layout.indirect {
    let ids: Vec<_> = (0..program.functions.len())
      .map(|i| layout.user(i))
      .collect();
    elements.active(
      None,
      &ConstExpr::i32_const(layout.table_base as i32),
      Elements::Functions(ids.into()),
    );
  }
  let mut memory = MemorySection::new();
  memory.memory(MemoryType {
    minimum: runtime.pages + (layout.data.len() as u64).div_ceil(65536),
    maximum: Some(MAX_PAGES),
    memory64: false,
    shared: false,
    page_size_log2: None,
  });
  let mut globals = runtime.globals;
  for (name, value) in &program.constants {
    let word = match value {
      Constant::Int(i) => *i,
      Constant::Bool(b) => i32::from(*b),
      Constant::Str(s) => layout.literals[s],
    };
    b.exports.export(name, ExportKind::Global, globals.len());
    globals.global(
      GlobalType {
        val_type: ValType::I32,
        mutable: false,
        shared: false,
      },
      &ConstExpr::i32_const(word),
    );
  }
  module
    .section(&memory)
    .section(&globals)
    .section(&b.exports);
  if !elements.is_empty() {
    module.section(&elements);
  }
  let mut data = runtime.data;
  if !layout.data.is_empty() {
    data.active(0, &ConstExpr::i32_const(layout.static_start), layout.data);
  }
  if runtime.data_count {
    module.section(&DataCountSection { count: data.len() });
  }
  module.section(&b.code);
  if !data.is_empty() {
    module.section(&data);
  }
  let mut names = NameSection::new();
  names.functions(&b.names);
  module.section(&names);
  Ok(module.finish())
}
