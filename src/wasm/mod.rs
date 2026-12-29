//! Emit wasm32. Link only the host operations reached by this program.

mod code;
mod exceptions;
mod managed;
mod runtime;

use crate::{
  ir::{Inst, Op, Program},
  resolve::Constant,
  syntax::Host,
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
  literals: BTreeMap<Constant, i32>,
  helpers: BTreeMap<Helper, u32>,
  host_calls: BTreeMap<Host, u32>,
  first_user: u32,
  indirect: bool,
  exceptions: bool,
  unicode_tables: bool,
  table_base: u32,
  static_start: i32,
  runtime: BTreeMap<String, u32>,
}

impl Layout {
  fn new(program: &Program) -> Result<(Self, managed::Runtime), String> {
    let mut layout = Self::default();
    let mut needed = BTreeSet::new();
    for value in program.constants.values() {
      if !matches!(value, Constant::Float(_)) {
        layout.intern(value);
      }
    }
    for func in &program.functions {
      layout.scan(&func.body, &mut needed);
    }
    if needed.contains(&Helper::GrowList) {
      needed.insert(Helper::List);
      needed.insert(Helper::Push);
    }
    if needed.contains(&Helper::ListConcat)
      || needed.contains(&Helper::ListRepeat)
      || needed.contains(&Helper::ListWithPrefix)
    {
      needed.insert(Helper::List);
    }
    if needed.contains(&Helper::StrIndex) {
      needed.insert(Helper::Scalar);
      needed.insert(Helper::StrOffset);
    }
    if needed.contains(&Helper::SeekCursor) {
      needed.insert(Helper::PrevCursor);
      needed.insert(Helper::Width);
    }
    if needed.contains(&Helper::JoinScalars)
      || needed.contains(&Helper::StrLength)
      || needed.contains(&Helper::StrOffset)
      || needed.contains(&Helper::Scalar)
    {
      needed.insert(Helper::Width);
    }
    // Function index zero is reserved for fd_write when present.
    let mut imports = u32::from(needed.contains(&Helper::Write));
    for helper in &needed {
      if let Helper::Host(kind) = helper {
        layout.host_calls.insert(*kind, imports);
        imports += 1;
      }
    }
    let variant = if layout.unicode_tables {
      managed::Variant::Unicode
    } else if needed.contains(&Helper::Eval) || needed.contains(&Helper::Eval4) {
      managed::Variant::Values
    } else {
      managed::Variant::Core
    };
    let mut runtime = managed::runtime(imports, variant)?;
    let mut index = imports + runtime.functions.len();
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

  fn intern(&mut self, value: &Constant) {
    if !self.literals.contains_key(value)
      && let Some(bytes) = value.wasm_storage()
    {
      self.literals.insert(value.clone(), self.data.len() as i32);
      self.data.extend(bytes);
      self.data.resize(self.data.len().next_multiple_of(4), 0);
    }
  }

  fn scan(&mut self, code: &[Inst], needed: &mut BTreeSet<Helper>) {
    for inst in code {
      let helper = match inst {
        Inst::If(_, a, b)
        | Inst::Finally(a, b)
        | Inst::Catch {
          body: a,
          handler: b,
          ..
        } => {
          self.exceptions |= !matches!(inst, Inst::If(..));
          self.scan(a, needed);
          self.scan(b, needed);
          continue;
        }
        Inst::Loop(body) => {
          self.scan(body, needed);
          continue;
        }
        Inst::Write(_) => Helper::Write,
        Inst::Push(..) => Helper::Push,
        Inst::PushByte(..) => Helper::PushByte,
        Inst::PushBuffer(_, _, source) => Helper::push_buffer(*source),
        Inst::Set(_, op) => match op {
          Op::ExceptionName(_) | Op::ExceptionMessage(_) => {
            for &kind in goo_runtime::ExceptionKind::ALL {
              self.intern(&exceptions::text(kind, op));
            }
            continue;
          }
          Op::Host(kind, _) => Helper::Host(*kind),
          Op::Invoke(..) => {
            self.indirect = true;
            continue;
          }
          Op::Str(s) => {
            self.intern(&Constant::Str(s.clone()));
            continue;
          }
          Op::Scalar(value) => {
            self.intern(value);
            continue;
          }
          Op::Apply(primitive, ..) => {
            self.unicode_tables |=
              primitive.lhs == goo_runtime::Kind::Str && primitive.op.case_name().is_some();
            Helper::Eval
          }
          Op::Format(..) => Helper::Eval4,
          Op::Classify(test, source, _) => {
            self.unicode_tables |= *source == goo_runtime::TextSource::Str && test.needs_table();
            Helper::Eval
          }
          Op::Keyed(..)
          | Op::GenericKey(..)
          | Op::Divmod(..)
          | Op::ModularPower(..)
          | Op::Sorted { .. } => Helper::Eval,
          Op::Sequence(_, args)
          | Op::Text(_, args)
          | Op::Hex(_, args)
          | Op::IntegerBytes(_, args) => Helper::evaluator(args.len()),
          Op::BytesFromList(_) | Op::ArrayFromList(_) => Helper::Bytes,
          Op::ListWithCapacity(_) => Helper::List,
          Op::ListWithPrefix(..) => Helper::ListWithPrefix,
          Op::ArrayWithPrefix(..) => Helper::ArrayWithPrefix,
          Op::GrowList(..) => Helper::GrowList,
          Op::Index(..) => Helper::Index,
          Op::StrEqual(..) => Helper::Equal,
          Op::StrLength(_) => Helper::StrLength,
          Op::JoinScalars { .. } => Helper::JoinScalars,
          Op::StrIndex(..) => Helper::StrIndex,
          Op::StrOffset(..) => Helper::StrOffset,
          Op::PrevCursor(..) => Helper::PrevCursor,
          Op::SeekCursor { .. } => Helper::SeekCursor,
          Op::ReadScalar(..) => Helper::Scalar,
          Op::IntToStr(_) => Helper::ToStr,
          Op::Concat(..) => Helper::Concat,
          Op::ConcatView(..) => Helper::ConcatView,
          Op::ListConcat(..) => Helper::ListConcat,
          Op::ListRepeat(..) => Helper::ListRepeat,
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
    let signature = self.types.id(arity, returns);
    self.add_typed(name, signature, body)
  }

  fn add_typed(&mut self, name: &str, signature: u32, body: Function) -> u32 {
    let index = self.imports.len() + self.functions.len();
    self.names.append(index, name);
    self.functions.function(signature);
    self.code.function(&body);
    index
  }

  fn wrapper(&mut self, name: &str, target: u32, params: &[Ty], result: &Ty, layout: &Layout) {
    let returns = *result != Ty::NoneType;
    let floats = params.contains(&Ty::Float);
    let signature = if floats || *result == Ty::Float {
      let external = |ty: &Ty| {
        if *ty == Ty::Float {
          ValType::F64
        } else {
          ValType::I32
        }
      };
      let index = self.types.section.len();
      self.types.section.ty().function(
        params.iter().map(external),
        returns.then(|| external(result)),
      );
      index
    } else {
      self.types.id(params.len(), returns)
    };
    let frame = params.len() as u32;
    let boxed = frame + 1;
    let mut body = Function::new([(if floats { 2 } else { 0 }, ValType::I32)]);
    let mut w = body.instructions();
    if floats {
      // Converting host f64s can collect before the callee enters. Keep
      // earlier boxes in a wrapper frame until the call returns.
      w.i32_const(frame as i32)
        .call(layout.runtime["gc_enter"])
        .local_set(frame);
    }
    if layout.exceptions {
      // At the public ABI an unhandled Goo exception remains a trap.
      w.block(BlockType::Result(ValType::I32));
      exceptions::protect(&mut w);
    }
    w.i32_const(0); // Empty closure environment for a package function.
    for (i, ty) in params.iter().enumerate() {
      let i = i as u32;
      match ty {
        Ty::Float => {
          w.i32_const(8)
            .call(layout.runtime["gc_atomic"])
            .local_tee(boxed)
            .local_get(i)
            .f64_store(WORD);
          w.local_get(frame).local_get(boxed).i32_store(MemArg {
            offset: 4 * u64::from(i),
            ..WORD
          });
          w.local_get(boxed);
        }
        Ty::Bool => {
          w.local_get(i).i32_eqz().i32_eqz();
        }
        Ty::NoneType => {
          w.local_get(i)
            .if_(BlockType::Empty)
            .unreachable()
            .end()
            .i32_const(0);
        }
        _ => {
          w.local_get(i);
        }
      }
    }
    w.call(target);
    if layout.exceptions {
      w.br(2);
      exceptions::caught(&mut w);
      if floats {
        w.call(layout.runtime["gc_leave"]);
      }
      w.unreachable().end();
    }
    if floats {
      w.call(layout.runtime["gc_leave"]);
    }
    match result {
      Ty::NoneType => {
        w.drop();
      }
      Ty::Float => {
        w.f64_load(WORD);
      }
      Ty::I32 | Ty::Bool | Ty::Exception(_) => {}
      _ => {
        w.call(layout.runtime["gc_pin"]);
      }
    }
    w.end();
    let index = self.add_typed(name, signature, body);
    self.exports.export(name, ExportKind::Func, index);
  }
}

pub fn check_target(program: &Program) -> Result<(), String> {
  program.check_standalone(crate::syntax::FunctionTarget::Wasm)?;
  program.reject_native("WebAssembly")?;
  if !program.tiles.is_empty() {
    return Err(
      "WebAssembly cannot run TileLang kernels. Use --target python for a Python host.".into(),
    );
  }
  if let Some(imports) = &program.python_imports {
    if imports.is_empty()
      && let Some(name) = &program.unannotated_function
    {
      return Err(format!(
        "WebAssembly cannot compile `{name}` with unannotated parameters. Use --target python or give each parameter a portable type."
      ));
    }
    let reason = imports.first().map_or("PyObject", String::as_str);
    return Err(format!(
      "WebAssembly cannot load Python import `{reason}`. Use --target python or move the Python integration to a separate package."
    ));
  }
  Ok(())
}

pub fn emit(program: &Program) -> Result<Vec<u8>, String> {
  check_target(program)?;
  let program = &*crate::link::full_arity(program);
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
  for (kind, &index) in &layout.host_calls {
    debug_assert_eq!(b.imports.len(), index);
    let params = if *kind == Host::ReadFile { 5 } else { 3 };
    b.imports.import(
      "goo",
      kind.name(),
      EntityType::Function(b.types.id(params, true)),
    );
    b.names.append(index, kind.name());
  }
  for (&helper, &id) in &layout.helpers {
    let index = b.add(
      &format!("goo::{helper:?}"),
      helper.arity(),
      helper.returns(),
      helper.body(&layout),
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
        &layout,
      );
    }
  }
  if let Some(entry) = program.entry {
    b.wrapper("_start", layout.user(entry), &[], &Ty::NoneType, &layout);
  }
  for &name in goo_runtime::HOST_FUNCTIONS {
    b.exports
      .export(name, ExportKind::Func, layout.runtime[name]);
  }
  b.exports.export("memory", ExportKind::Memory, 0);

  let mut module = Module::new();
  let mut tags = TagSection::new();
  if layout.exceptions {
    tags.tag(TagType {
      kind: TagKind::Exception,
      func_type_idx: b.types.id(1, false),
    });
  }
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
    let (val_type, initializer) = match value {
      Constant::Float(bits) => (ValType::F64, ConstExpr::f64_const(Ieee64::new(*bits))),
      _ => {
        let word = match value {
          Constant::I32(i) => *i,
          Constant::Bool(b) => i32::from(*b),
          Constant::None => 0,
          _ => layout.literals[value],
        };
        (ValType::I32, ConstExpr::i32_const(word))
      }
    };
    b.exports.export(name, ExportKind::Global, globals.len());
    globals.global(
      GlobalType {
        val_type,
        mutable: false,
        shared: false,
      },
      &initializer,
    );
  }
  module.section(&memory);
  if layout.exceptions {
    module.section(&tags);
  }
  module.section(&globals).section(&b.exports);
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
