//! Direct CPython code generation. Both the assembler and the .pyc
//! serializer run entirely in Rust. The interpreter is only a runtime.

mod assembler;
mod emit;
mod inputs;
mod listing;
mod marshal;
mod parameters;
mod runtime;
mod stubs;
pub use listing::{FunctionListing, inspect};
pub(crate) use parameters::Parameters;
pub use parameters::is_keyword;
pub use stubs::{STUB_HEADER, emit_stub};
mod version;
pub use version::Version;

use crate::{
  ir::{Function, Program, PythonDefaults},
  syntax::Host,
  types::Ty,
};
use assembler::{Assembler, Byte::*, Label};
use marshal::{Code, Constant, Literal};
use std::{collections::BTreeMap, ffi::OsString};

type Result<T> = std::result::Result<T, String>;

pub fn interpreter() -> OsString {
  Version::default().interpreter()
}

/// Assemble a standalone module. Internal names use a prefix that cannot
/// collide with Goolang identifiers, even if the package exports a builtin.
pub fn emit(program: &Program) -> Result<Vec<u8>> {
  emit_for(program, Version::default())
}

pub fn emit_for(program: &Program, version: Version) -> Result<Vec<u8>> {
  emit_module(program, version, None, None)
}

/// Assemble all selected tests once. Each invocation supplies a test name
/// in `argv[1]` so an exception cannot stop later tests from being run.
pub fn emit_tests(suite: &crate::TestSuite, version: Version) -> Result<Vec<u8>> {
  emit_module(&suite.program, version, Some(suite), None)
}

fn emit_module(
  program: &Program,
  version: Version,
  tests: Option<&crate::TestSuite>,
  mut listing: Option<&mut Vec<FunctionListing>>,
) -> Result<Vec<u8>> {
  let (prepared, callables) = crate::ir::callables::prepare(program);
  let program = prepared.as_ref();
  let mut module = Builder::new(version, "<module>", 0, 0, true);
  for builtin in [
    "abs",
    "divmod",
    "pow",
    "round",
    "bin",
    "oct",
    "hex",
    "ord",
    "chr",
    "bool",
    "bytes",
    "bytearray",
    "memoryview",
    "range",
    "slice",
    "complex",
    "float",
    "dict",
    "list",
    "tuple",
    "set",
    "frozenset",
    "sorted",
    "map",
    "getattr",
    "int",
    "len",
    "str",
    "type",
    "AssertionError",
    "IndexError",
    "OverflowError",
    "TypeError",
    "ValueError",
  ] {
    module.load_name(builtin);
    module.store_name(&format!("${builtin}"));
  }

  module.callable(|m| m.load_name("type"));
  module.literal(Literal::None);
  module.asm.op(Call, 1);
  module.store_name("$NoneType");
  if program
    .functions
    .iter()
    .any(|f| f.python_result().1 == Some(&Ty::PyObject))
  {
    module.load_name("BaseException");
    module.store_name("$BaseException");
  }
  module.int(0);
  module.literal(Literal::None);
  let sys = module.name("sys");
  module.asm.op(ImportName, sys);
  module.store_name("$sys");
  module.link_runtime(program)?;
  let arguments = program.uses_host(Host::Argument);
  if arguments {
    // Libraries and the test dispatcher have no application arguments.
    module.asm.op(BuildTuple, 0);
    module.store_name("$args");
  }
  if program.uses_host(Host::Environment) {
    module.import_python("os.environ");
  }
  module.link_files(program)?;
  let callbacks = program.python_callbacks();
  if let Some(imports) = &program.python_imports {
    for name in ["repr", "isinstance", "issubclass", "callable"] {
      module.load_name(name);
      module.store_name(&format!("${name}"));
    }
    // A binding has one outer recovery boundary. Save the built-in
    // before a Python import or public Goo name can shadow it.
    if program.functions.iter().any(|f| {
      f.body
        .iter()
        .any(|i| matches!(i, crate::ir::Inst::TryPython { .. }))
    }) {
      module.load_name("Exception");
      module.store_name("$Exception");
    }
    for path in imports {
      module.import_python(path);
    }
    if !callbacks.is_empty() && !imports.contains("functools.partial") {
      module.import_python("functools.partial");
    }
  }
  module.define("$write", emit::write_function(version)?);

  for (name, value) in &program.constants {
    module.scalar(value);
    module.store_name(name);
  }
  let mut inputs = inputs::Inputs::new(&mut module, program, callables)?;
  for (id, function) in program.functions.iter().enumerate() {
    let internal = format!("$f{id}");
    let mut f = Builder::new(
      version,
      &function.name,
      function.params.len() as u32 + 1,
      function.locals,
      false,
    );
    let mut flow = emit::Flow::default();
    if callbacks.contains(&id) {
      let params = Parameters::new(function);
      f.code.positional_only = params.positional_only as u32 + 1;
      if !params.names.is_empty() {
        // functools.partial binds the hidden closure positionally.
        let mut hidden = "_closure".to_owned();
        while params.names.contains(&hidden) {
          hidden.push('_');
        }
        f.code.parameter_names.push(hidden);
        f.code.parameter_names.extend(params.names);
      }
      flow.callback = Some(function.python_result());
    }
    f.block(&function.body, &mut flow);
    // A public Goo declaration can shadow a builtin in the module.
    for path in [
      "builtins.min",
      "builtins.max",
      "builtins.iter",
      "builtins.object",
      "builtins.next",
    ] {
      if f.names.contains_key(&format!("$python.{path}")) {
        module.require_import(path);
      }
    }
    module.link_python_results(&f)?;
    module.link_complex_helpers(&f)?;
    module.link_decimal_digits(&f);
    module.link_text_escapes(&f);
    module.link_case_tables(&f)?;
    module.link_character_tests(&f);
    module.link_line_checks(&f)?;
    module.link_tab_checks(&f)?;
    module.link_translations(&f)?;
    module.link_hex_checks(&f)?;
    module.define(&internal, f.finish_recording(listing.as_deref_mut())?);
    if function.public || program.entry == Some(id) {
      inputs.prepare(&mut module, &function.params)?;
      let public = wrapper(function, &internal, version, &inputs);
      module.link_python_results(&public)?;
      module.define_with_defaults(
        &function.name,
        public.finish()?,
        function.python_defaults.len() as u32,
      );
    }
  }
  if program.entry.is_some() || tests.is_some() {
    module.load_name("__name__");
    module.text("__main__");
    module.asm.op(CompareOp, emit::EQ);
    let skip = module.asm.label();
    module.asm.jump(PopJumpIfFalse, skip);
    if let Some(suite) = tests {
      module.load_name("$sys");
      module.attr("argv");
      module.int(1);
      module.asm.op(BinarySubscript, 0);
      module.store_name("$test");
      for name in suite.names() {
        module.load_name("$test");
        module.text(name);
        module.asm.op(CompareOp, emit::EQ);
        let next = module.asm.label();
        module.asm.jump(PopJumpIfFalse, next);
        module.callable(|f| f.load_name(name));
        module.asm.op(Call, 0);
        module.asm.op(ReturnValue, 0);
        module.asm.mark(next);
      }
      module.raise("$TypeError", "unknown test");
    } else {
      if arguments {
        module.load_name("$sys");
        module.attr("argv");
        module.callable(|m| m.load_name("$slice"));
        module.int(1);
        module.literal(Literal::None);
        module.asm.op(Call, 2);
        module.asm.op(BinarySubscript, 0);
        module.store_name("$args");
      }
      module.callable(|f| f.load_name("main"));
      module.asm.op(Call, 0);
      module.asm.op(PopTop, 0);
    }
    module.asm.mark(skip);
  }
  marshal::pyc(&module.finish()?, version)
}

fn wrapper(
  function: &Function,
  internal: &str,
  version: Version,
  inputs: &inputs::Inputs,
) -> Builder {
  let count = function.params.len() as u32;
  let mut f = Builder::new(version, &function.name, count, count, false);
  let params = Parameters::new(function);
  f.code.positional_only = params.positional_only as u32;
  f.code.parameter_names = params.names;
  if f.forward_add(function) {
    return f;
  }
  let required = params.required;
  for (i, ty) in function.params.iter().enumerate() {
    inputs.parameter(&mut f, ty, i as u32, i >= required);
  }
  // Convert every supplied value before allowing any default effects.
  if let PythonDefaults::Initializers(defaults) = &function.python_defaults {
    for (i, default) in defaults.iter().enumerate() {
      let arg = (required + i) as u32;
      let provided = f.asm.label();
      f.load(arg);
      f.literal(Literal::Ellipsis);
      f.asm.op(IsOp, 0);
      f.asm.jump(PopJumpIfFalse, provided);
      f.global(&format!("$f{}", default.function), true);
      f.literal(Literal::None);
      for &slot in &default.inputs {
        f.load(slot as u32);
      }
      f.asm.op(Call, default.inputs.len() as u32 + 1);
      f.asm.op(StoreFast, arg);
      f.asm.mark(provided);
    }
  }
  let flags = if let PythonDefaults::Bound { entry, count } = &function.python_defaults {
    f.global(&format!("$f{entry}"), true);
    *count as u32
  } else {
    f.global(internal, true);
    0
  };
  f.literal(Literal::None);
  for i in 0..count {
    f.load(i);
  }
  for i in count - flags..count {
    f.load(i);
    f.literal(Literal::Ellipsis);
    f.asm.op(IsOp, 1);
  }
  f.asm.op(Call, count + flags + 1);
  let (result, error) = function.python_result();
  if result.has_python_union() {
    f.callback_result(result, error);
  } else if let Some(error) = error {
    f.unwrap_export(error);
  }
  f.asm.op(ReturnValue, 0);
  f
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Transfer {
  FromPython,
  ToPython,
}

struct Builder {
  asm: Assembler,
  code: Code,
  literals: BTreeMap<Literal, u32>,
  names: BTreeMap<String, u32>,
  result_types: std::collections::BTreeSet<(Transfer, Ty)>,
}

impl Builder {
  fn new(version: Version, name: &str, arguments: u32, locals: u32, module: bool) -> Self {
    let mut asm = Assembler::new(version);
    asm.op(Resume, 0);
    let mut builder = Self {
      asm,
      code: Code {
        name: name.to_owned(),
        filename: "<goolang>".into(),
        line: 1,
        module,
        arguments,
        positional_only: 0,
        parameter_names: vec![],
        locals,
        stack: 0,
        bytecode: vec![],
        exceptions: vec![],
        constants: vec![],
        names: vec![],
      },
      literals: BTreeMap::new(),
      names: BTreeMap::new(),
      result_types: Default::default(),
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

  // LOAD_GLOBAL handles this ordering itself. Other callable expressions
  // put the NULL sentinel below the callable in 3.12 and above it in 3.13+.
  fn callable(&mut self, load: impl FnOnce(&mut Self)) {
    let first = self.asm.version == Version::Py312;
    if first {
      self.asm.op(PushNull, 0);
    }
    load(self);
    if !first {
      self.asm.op(PushNull, 0);
    }
  }

  fn require_import(&mut self, path: &str) {
    if !self.names.contains_key(&format!("$python.{path}")) {
      self.import_python(path);
    }
  }

  fn import_python(&mut self, path: &str) {
    self.int(0);
    let (parent, member) = match path.rsplit_once('.') {
      Some((parent, member)) => {
        self.literal(Literal::StringTuple(vec![member.to_owned()]));
        (parent, Some(member))
      }
      None => {
        self.literal(Literal::None);
        (path, None)
      }
    };
    let id = self.name(parent);
    self.asm.op(ImportName, id);
    if let Some(member) = member {
      self.attr(member);
    }
    self.store_name(&format!("$python.{path}"));
  }

  fn keyword_call(&mut self, argc: u32, names: &[impl AsRef<str>]) {
    let keywords = self.constant(Literal::StringTuple(
      names.iter().map(|s| s.as_ref().to_owned()).collect(),
    ));
    if self.asm.version == Version::Py312 {
      self.asm.op(KwNames, keywords);
      self.asm.op(Call, argc);
    } else {
      self.asm.op(LoadConst, keywords);
      self.asm.op(CallKw, argc);
    }
  }

  fn dictionary_items(&mut self, value: u32) {
    self.callable(|f| {
      f.load(value);
      f.attr("items");
    });
    self.asm.op(Call, 0);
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

  fn scalar(&mut self, value: &goo_runtime::Scalar) {
    use goo_runtime::Scalar as S;
    match value {
      S::None => self.literal(Literal::None),
      S::I32(n) => self.int(i64::from(*n)),
      S::Bool(b) => self.literal(Literal::Bool(*b)),
      S::Str(s) => self.text(s),
      S::Float(bits) => self.literal(Literal::Float(*bits)),
      S::Complex(re, im) => self.literal(Literal::Complex(*re, *im)),
      S::Bytes(bytes) => self.literal(Literal::Bytes(bytes.clone())),
      S::Int(n) => {
        // CPython marshals arbitrary integers in little-endian 15-bit
        // digits. Pack bytes once, without decimal formatting or parsing.
        let count = n.bits().div_ceil(15) as usize;
        let mut digits = Vec::with_capacity(count);
        let mut bits = 0u32;
        let mut available = 0;
        for byte in n.to_bytes_le().1 {
          bits |= u32::from(byte) << available;
          available += 8;
          if available >= 15 {
            digits.push((bits & 0x7fff) as u16);
            bits >>= 15;
            available -= 15;
          }
        }
        if bits != 0 {
          digits.push(bits as u16);
        }
        debug_assert_eq!(digits.len(), count);
        self.literal(Literal::Long(n < &0.into(), digits));
      }
    }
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
    self.define_with_defaults(name, function, 0);
  }

  fn define_with_defaults(&mut self, name: &str, function: Code, defaults: u32) {
    if defaults > 0 {
      for _ in 0..defaults {
        self.literal(Literal::Ellipsis);
      }
      self.asm.op(BuildTuple, defaults);
    }
    let id = self.code.constants.len() as u32;
    self
      .code
      .constants
      .push(Constant::Function(Box::new(function)));
    self.asm.op(LoadConst, id);
    self.make_function(defaults > 0);
    self.store_name(name);
  }

  fn make_function(&mut self, defaults: bool) {
    // From 3.13 onward the defaults tuple is attached after creation.
    if defaults && self.asm.version == Version::Py312 {
      self.asm.op(MakeFunction, 1);
    } else {
      self.asm.op(MakeFunction, 0);
      if defaults {
        self.asm.op(SetFunctionAttribute, 1);
      }
    }
  }

  // The outer result stays in a private wrapper local. Goo calls use
  // the original function directly and keep both the tag and payload.
  fn unwrap_export(&mut self, error: &Ty) {
    let result = self.code.locals;
    self.code.locals += 1;
    self.asm.op(StoreFast, result);
    let field = |f: &mut Self, index| {
      f.load(result);
      f.int(index);
      f.asm.op(BinarySubscript, 0);
    };
    let success = self.asm.label();
    field(self, 0);
    self.int(0);
    self.asm.op(CompareOp, emit::EQ);
    self.asm.jump(PopJumpIfTrue, success);
    if *error == Ty::Str {
      self.global("$ValueError", true);
      field(self, 1);
      self.asm.op(Call, 1);
    } else {
      // raise accepts classes too. Only allow real instances, even if
      // the object's __class__ property pretends to be an exception.
      let valid = self.asm.label();
      self.global("$issubclass", true);
      self.global("$type", true);
      field(self, 1);
      self.asm.op(Call, 1);
      self.global("$BaseException", false);
      self.asm.op(Call, 2);
      self.asm.jump(PopJumpIfTrue, valid);
      self.raise(
        "$TypeError",
        "expected an exception instance in Result::Err",
      );
      self.asm.mark(valid);
      field(self, 1);
    }
    self.asm.op(RaiseVarargs, 1);
    self.asm.mark(success);
    field(self, 1);
  }

  fn raise(&mut self, exception: &str, message: &str) {
    self.global(exception, true);
    self.text(message);
    self.asm.op(Call, 1);
    self.asm.op(RaiseVarargs, 1);
  }

  fn finish(self) -> Result<Code> {
    self.finish_recording(None)
  }

  fn finish_recording(mut self, listing: Option<&mut Vec<FunctionListing>>) -> Result<Code> {
    // A concrete final instruction also gives unreachable forward jumps a
    // valid destination after the last return in a structured branch.
    self.literal(Literal::None);
    self.asm.op(ReturnValue, 0);
    (self.code.bytecode, self.code.stack, self.code.exceptions) = match listing {
      None => self.asm.finish()?,
      Some(output) => {
        let mut body = String::new();
        let assembled = self.asm.finish_with(|offset, op, arg| {
          listing::instruction(&mut body, &self.code, offset, op, arg);
        })?;
        output.push(FunctionListing {
          name: self.code.name.clone(),
          bytes: assembled.0.len(),
          body,
        });
        assembled
      }
    };
    Ok(self.code)
  }
}
