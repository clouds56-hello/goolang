//! Direct CPython 3.14 code generation. Both the assembler and the .pyc
//! serializer run entirely in Rust. The interpreter is only a runtime.

mod assembler;
mod emit;
mod marshal;

use crate::{
  ir::{Function, Program},
  types::Ty,
};
use assembler::{Assembler, Byte::*, Label};
use marshal::{Code, Constant, Literal};
use std::{collections::BTreeMap, ffi::OsString};

type Result<T> = std::result::Result<T, String>;

pub const VERSION: &str = "3.14";

pub fn interpreter() -> OsString {
  std::env::var_os("GOO_PYTHON").unwrap_or_else(|| "python3".into())
}

/// Assemble a standalone module. Internal names use a prefix that cannot
/// collide with Goolang identifiers, even if the package exports a builtin.
pub fn emit(program: &Program) -> Result<Vec<u8>> {
  let mut module = Builder::new("<module>", 0, 0, true);
  for builtin in [
    "abs",
    "bool",
    "getattr",
    "int",
    "len",
    "str",
    "type",
    "AssertionError",
    "IndexError",
    "OverflowError",
    "TypeError",
  ] {
    module.load_name(builtin);
    module.store_name(&format!("${builtin}"));
  }

  module.int(0);
  module.literal(Literal::None);
  let sys = module.name("sys");
  module.asm.op(ImportName, sys);
  module.store_name("$sys");
  module.define("$write", emit::write_function()?);

  for (id, function) in program.functions.iter().enumerate() {
    let internal = format!("$f{id}");
    let mut f = Builder::new(
      &function.name,
      function.params.len() as u32 + 1,
      function.locals,
      false,
    );
    f.block(&function.body, None);
    module.define(&internal, f.finish()?);
    if function.public || program.entry == Some(id) {
      module.define(&function.name, wrapper(function, &internal)?);
    }
  }
  if program.entry.is_some() {
    module.load_name("__name__");
    module.text("__main__");
    module.asm.op(CompareOp, emit::EQ);
    let skip = module.asm.label();
    module.asm.jump(PopJumpIfFalse, skip);
    module.load_name("main");
    module.asm.op(PushNull, 0);
    module.asm.op(Call, 0);
    module.asm.op(PopTop, 0);
    module.asm.mark(skip);
  }
  marshal::pyc(&module.finish()?)
}

fn wrapper(function: &Function, internal: &str) -> Result<Code> {
  let count = function.params.len() as u32;
  let mut f = Builder::new(&function.name, count, count, false);
  for (i, ty) in function.params.iter().enumerate() {
    let expected = match ty {
      Ty::I32 => "$int",
      Ty::Bool => "$bool",
      Ty::Str => "$str",
      _ => continue,
    };
    let arg = i as u32;
    f.global("$type", true);
    f.load(arg);
    f.asm.op(Call, 1);
    f.global(expected, false);
    f.asm.op(IsOp, 1); // is not
    let valid = f.asm.label();
    f.asm.jump(PopJumpIfFalse, valid);
    f.raise("$TypeError", &format!("expected {ty}"));
    f.asm.mark(valid);
    if *ty == Ty::I32 {
      f.load(arg);
      f.wrap();
      f.asm.op(StoreFast, arg);
    }
  }
  f.global(internal, true);
  f.literal(Literal::None);
  for i in 0..count {
    f.load(i);
  }
  f.asm.op(Call, count + 1);
  f.asm.op(ReturnValue, 0);
  f.finish()
}

struct Builder {
  asm: Assembler,
  code: Code,
  literals: BTreeMap<Literal, u32>,
  names: BTreeMap<String, u32>,
}

impl Builder {
  fn new(name: &str, arguments: u32, locals: u32, module: bool) -> Self {
    let mut asm = Assembler::default();
    asm.op(Resume, 0);
    let mut builder = Self {
      asm,
      code: Code {
        name: name.to_owned(),
        filename: "<goolang>".into(),
        line: 1,
        module,
        arguments,
        locals,
        stack: 0,
        bytecode: vec![],
        constants: vec![],
        names: vec![],
      },
      literals: BTreeMap::new(),
      names: BTreeMap::new(),
    };
    // Reserve co_consts[0] for the optional docstring.
    builder.constant(Literal::None);
    builder
  }

  fn name(&mut self, name: &str) -> u32 {
    if let Some(id) = self.names.get(name) {
      return *id;
    }
    let id = self.code.names.len() as u32;
    self.code.names.push(name.to_owned());
    self.names.insert(name.to_owned(), id);
    id
  }

  fn load_name(&mut self, name: &str) {
    let id = self.name(name);
    self.asm.op(LoadName, id);
  }

  fn store_name(&mut self, name: &str) {
    let id = self.name(name);
    self.asm.op(StoreName, id);
  }

  fn global(&mut self, name: &str, callable: bool) {
    let id = self.name(name);
    self.asm.op(LoadGlobal, (id << 1) | u32::from(callable));
  }

  fn attr(&mut self, name: &str) {
    let id = self.name(name);
    self.asm.op(LoadAttr, id << 1);
  }

  fn constant(&mut self, value: Literal) -> u32 {
    *self.literals.entry(value.clone()).or_insert_with(|| {
      let id = self.code.constants.len() as u32;
      self.code.constants.push(Constant::Data(value));
      id
    })
  }

  fn literal(&mut self, value: Literal) {
    let id = self.constant(value);
    self.asm.op(LoadConst, id);
  }

  fn int(&mut self, n: i64) {
    self.literal(Literal::Int(n));
  }
  fn text(&mut self, text: &str) {
    self.literal(Literal::Text(text.to_owned()));
  }
  fn load(&mut self, local: u32) {
    self.asm.op(LoadFastCheck, local);
  }

  fn define(&mut self, name: &str, function: Code) {
    let id = self.code.constants.len() as u32;
    self
      .code
      .constants
      .push(Constant::Function(Box::new(function)));
    self.asm.op(LoadConst, id);
    self.asm.op(MakeFunction, 0);
    self.store_name(name);
  }

  fn raise(&mut self, exception: &str, message: &str) {
    self.global(exception, true);
    self.text(message);
    self.asm.op(Call, 1);
    self.asm.op(RaiseVarargs, 1);
  }

  fn finish(mut self) -> Result<Code> {
    // A concrete final instruction also gives unreachable forward jumps a
    // valid destination after the last return in a structured branch.
    self.literal(Literal::None);
    self.asm.op(ReturnValue, 0);
    (self.code.bytecode, self.code.stack) = self.asm.finish()?;
    Ok(self.code)
  }
}
