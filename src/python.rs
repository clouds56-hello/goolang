//! Direct CPython code generation. Both the assembler and the .pyc
//! serializer run entirely in Rust. The interpreter is only a runtime.

mod assembler;
mod bundle;
pub use bundle::{Bundle, bundle_for, bundle_tests, distribution_for};
pub(crate) mod dictionaries;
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
  ir::{Function, Op, Program, PythonDefaults},
  syntax::Host,
  types::Ty,
};
use assembler::{Assembler, Byte::*, Label};
use marshal::{Code, Constant, Literal};
use std::{collections::BTreeMap, ffi::OsString, rc::Rc};

type Result<T> = std::result::Result<T, String>;

pub fn interpreter() -> OsString {
  Version::default().interpreter()
}

/// Assemble one bytecode file. Wasm functions use the installed host.
/// Use `bundle_for` to include local extension libraries.
pub fn emit(program: &Program) -> Result<Vec<u8>> {
  emit_for(program, Version::default())
}

pub fn check_target(program: &Program) -> Result<()> {
  crate::link::placement::Parts::new(program).check()
}

pub fn emit_for(program: &Program, version: Version) -> Result<Vec<u8>> {
  bundle::single(program, version, None)
}

/// Assemble all selected tests once. Each invocation supplies a test name
/// in `argv[1]` so an exception cannot stop later tests from being run.
pub fn emit_tests(suite: &crate::TestSuite, version: Version) -> Result<Vec<u8>> {
  bundle::single(&suite.program, version, Some(suite))
}

fn emit_module(
  parts: &crate::link::placement::Parts<'_>,
  version: Version,
  tests: Option<&crate::TestSuite>,
  wasm_suffix: Option<&str>,
  mut listing: Option<&mut Vec<FunctionListing>>,
) -> Result<Vec<u8>> {
  parts.check()?;
  let program = parts.host.as_ref();
  let python_source = program.python_imports.is_some();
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
    "issubclass",
    "BaseException",
    "AssertionError",
    "IndexError",
    "OverflowError",
    "TypeError",
    "ValueError",
  ] {
    module.load_name(builtin);
    module.store_name(&format!("${builtin}"));
  }

  if program
    .python_classes
    .values()
    .any(|c| c.methods.values().any(|m| m.is_static))
  {
    module.load_name("staticmethod");
    module.store_name("$staticmethod");
  }
  for kind in program.exception_classes() {
    let name = kind.name();
    if !matches!(
      name,
      "AssertionError" | "IndexError" | "OverflowError" | "TypeError" | "ValueError"
    ) {
      module.load_name(name);
      module.store_name(&format!("${name}"));
    }
  }
  module.callable(|m| m.load_name("type"));
  module.literal(Literal::None);
  module.asm.op(Call, 1);
  module.store_name("$NoneType");
  module.int(0);
  module.literal(Literal::None);
  let sys = module.name("sys");
  module.asm.op(ImportName, sys);
  module.store_name("$sys");
  module.link_targets(parts, wasm_suffix)?;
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
  let fallible: Rc<[bool]> = program
    .functions
    .iter()
    .map(|f| f.result.result_parts().is_some())
    .collect();
  let mut as_value = vec![false; fallible.len()];
  if fallible.contains(&true) {
    module.define_failure();
    program.visit_ops(|op| {
      if let Op::Closure(id, _) = op {
        as_value[*id] = true;
      }
    });
    for function in &program.functions {
      if let PythonDefaults::Initializers(defaults) = &function.python_defaults {
        for default in defaults {
          as_value[default.function] = true;
        }
      }
    }
  }
  if let Some(imports) = &program.python_imports {
    for name in ["repr", "isinstance", "callable"] {
      module.load_name(name);
      module.store_name(&format!("${name}"));
    }
    for path in imports {
      module.import_python(path);
    }
    if !callbacks.is_empty() && !imports.contains("functools.partial") {
      module.import_python("functools.partial");
    }
  }
  for (binding, data) in crate::tilelang::runtime_plans(program) {
    module.require_import("json.loads");
    module.callable(|m| m.load_name("$python.json.loads"));
    module.literal(Literal::Bytes(data));
    module.asm.op(Call, 1);
    module.store_name(&binding);
  }
  module.define("$write", emit::write_function(version)?);
  module.link_dictionaries(&dictionaries::types(program, python_source))?;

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
    f.dictionaries = module.dictionaries.clone();
    f.fallible = fallible.clone();
    f.split_results(function);
    f.returns_result = fallible[id] && !callbacks.contains(&id);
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
      flow.callback = Some(function);
    }
    if let Some(target) = function.target {
      f.call_target(target, id, function.params.len() as u32);
    } else {
      f.block(&function.body, &mut flow);
    }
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
    if fallible[id] && as_value[id] {
      module.define_result_adapter(function, id)?;
    }
    if function.python_export() || program.entry == Some(id) {
      inputs.prepare(&mut module, &function.params)?;
      let mut public = wrapper(function, &internal, &module, &inputs, &fallible);
      let slot = if let Some((owner, member)) = function.class_member() {
        let class = owner.rsplit("::").next().unwrap();
        public.code.name = member.to_owned();
        public.code.qualified_name = Some(format!("{class}.{member}"));
        format!("$method.{id}")
      } else {
        function.name.clone()
      };
      module.link_python_results(&public)?;
      module.define_with_defaults(
        &slot,
        public.finish()?,
        function.python_defaults.len() as u32,
      );
    }
  }
  module.define_python_classes(program);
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
  module: &Builder,
  inputs: &inputs::Inputs,
  fallible: &[bool],
) -> Builder {
  let count = function.params.len() as u32;
  let mut f = Builder::new(module.asm.version, &function.name, count, count, false);
  f.dictionaries = module.dictionaries.clone();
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
      f.global(&emit::value_entry(default.function, fallible), true);
      f.literal(Literal::None);
      for &slot in &default.inputs {
        f.load(slot as u32);
      }
      f.asm.op(Call, default.inputs.len() as u32 + 1);
      f.asm.op(StoreFast, arg);
      f.asm.mark(provided);
    }
  }
  let call = |f: &mut Builder| {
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
  };
  let (result, error) = function.python_result();
  if let Some(error) = error {
    f.call_export(function, error, call);
  } else {
    call(&mut f);
  }
  if f.contains_shared_dictionary(result) {
    let slot = f.code.locals;
    f.code.locals += 1;
    f.asm.op(StoreFast, slot);
    f.shared_argument(slot, result);
  } else if result.has_python_union() {
    f.snapshot_result(result);
  }
  f.asm.op(ReturnValue, 0);
  f
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Transfer {
  FromPython,
  Key,
  ToPython,
  Argument,
}

struct Builder {
  asm: Assembler,
  code: Code,
  literals: BTreeMap<Literal, u32>,
  names: BTreeMap<String, u32>,
  result_types: std::collections::BTreeSet<(Transfer, Ty)>,
  dictionaries: Rc<std::collections::BTreeSet<Ty>>,
  fallible: Rc<[bool]>,
  returns_result: bool,
  result_tags: BTreeMap<u32, u32>,
}

impl Builder {
  fn new(version: Version, name: &str, arguments: u32, locals: u32, module: bool) -> Self {
    let mut asm = Assembler::new(version);
    asm.op(Resume, 0);
    let mut builder = Self {
      asm,
      code: Code {
        name: name.to_owned(),
        qualified_name: None,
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
      dictionaries: Default::default(),
      fallible: Default::default(),
      returns_result: false,
      result_tags: BTreeMap::new(),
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

  // Ordinary Python functions in the type namespace are descriptors.
  // Reading one on an instance binds self and preserves overrides.
  fn define_python_classes(&mut self, program: &Program) {
    for (key, class) in &program.python_classes {
      self.callable(|m| m.load_name("$type"));
      self.text(&class.name);
      self.load_name(&format!("$python.{}", class.base));
      self.asm.op(BuildTuple, 1);
      self.text("__module__");
      self.load_name("__name__");
      for (member, method) in &class.methods {
        self.text(member);
        // A static descriptor wraps the decorated function, never its arguments.
        if method.is_static {
          self.callable(|m| m.load_name("$staticmethod"));
        }
        for decorator in &method.decorators {
          self.callable(|m| m.load_name(&format!("$python.{decorator}")));
        }
        self.load_name(&format!("$method.{}", method.function));
        for _ in &method.decorators {
          self.asm.op(Call, 1);
        }
        if method.is_static {
          self.asm.op(Call, 1);
        }
      }
      self.asm.op(BuildMap, class.methods.len() as u32 + 1);
      self.asm.op(Call, 3);
      let slot = format!("$python.{}", crate::ir::PythonClass::binding(key));
      self.store_name(&slot);
      if class.public {
        self.load_name(&slot);
        self.store_name(&class.name);
      }
    }
  }

  fn require_import(&mut self, path: &str) {
    if !self.names.contains_key(&format!("$python.{path}")) {
      self.import_python(path);
    }
  }

  fn import_python(&mut self, path: &str) {
    if path == crate::tilelang::CACHE {
      // An absent or older runtime uses the ordinary Goo cache. A newer
      // runtime can supply a versioned warm-launch adapter for this module.
      self.callable(|m| {
        m.callable(|m| m.load_name("$getattr"));
        m.load_name("$tile_runtime");
        m.text("tile_cache_v1");
        m.load_name("$dict");
        m.asm.op(Call, 3);
      });
      self.asm.op(Call, 0);
      self.store_name(&format!("$python.{path}"));
      return;
    }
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
    if let Some(&tag) = self.result_tags.get(&local) {
      self.asm.op(LoadFastCheck, tag);
      self.asm.op(LoadFastCheck, local);
      self.asm.op(BuildTuple, 2);
    } else {
      self.asm.op(LoadFastCheck, local);
    }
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

  fn store_temp(&mut self) -> u32 {
    let slot = self.code.locals;
    self.code.locals += 1;
    self.asm.op(StoreFast, slot);
    slot
  }

  fn unwrap_export(&mut self, function: &Function, error: &Ty) {
    let result = self.store_temp();
    let success = self.asm.label();
    self.field(result, 0);
    self.asm.op(ToBool, 0);
    self.asm.jump(PopJumpIfFalse, success);
    self.field(result, 1);
    self.raise_export(function, error);
    self.asm.mark(success);
    self.field(result, 1);
  }

  // Convert only the active error arm. In particular a widened Python
  // exception must retain its identity and the traceback of the caller.
  fn raise_export(&mut self, function: &Function, error: &Ty) {
    let value = self.store_temp();
    if let Ty::Union(arms) = error {
      for (tag, arm) in arms.iter().enumerate() {
        let next = self.asm.label();
        self.field(value, 0);
        self.int(tag as i64);
        self.asm.op(CompareOp, emit::EQ);
        self.asm.jump(PopJumpIfFalse, next);
        self.field(value, 1);
        self.raise_export(function, arm);
        self.asm.mark(next);
      }
      self.raise("$TypeError", "invalid Result error tag");
      return;
    }
    if matches!(error, Ty::PyObject | Ty::Exception(_)) {
      // raise accepts classes too. Only allow real instances, even if
      // the object's __class__ property pretends to be an exception.
      let valid = self.asm.label();
      self.global("$issubclass", true);
      self.global("$type", true);
      self.load(value);
      self.asm.op(Call, 1);
      self.global("$BaseException", false);
      self.asm.op(Call, 2);
      self.asm.jump(PopJumpIfTrue, valid);
      self.raise(
        "$TypeError",
        "expected an exception instance in Result::Err",
      );
      self.asm.mark(valid);
      self.load(value);
    } else {
      self.global("$ValueError", true);
      if error.is_none_error() {
        self.field(value, 0);
      } else if error.python_output() {
        self.load(value);
        self.snapshot_result(error);
      } else if let Some(id) = function.python_error_format(error) {
        self.global(&format!("$f{id}"), true);
        self.literal(Literal::None);
        self.load(value);
        self.asm.op(Call, 2);
      } else {
        self.text(&format!("Goo error of type {error}"));
      }
      self.asm.op(Call, 1);
    }
    self.asm.op(RaiseVarargs, 1);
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
