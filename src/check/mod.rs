//! Check package bodies and lower expression-valued control flow.

mod assignment;
mod calls;
mod collections;
mod conditions;
mod context;
mod contexts;
mod contracts;
mod control;
mod data;
mod display;
mod equality;
mod exceptions;
mod generated;
mod inspect;
mod kernels;
mod list_ops;
mod loops;
mod native;
mod nullable;
mod operands;
mod operators;
mod patterns;
mod python;
mod related;
mod requirements;
mod returns;
mod sequences;
mod text;
mod transparent;
mod traversal;
mod tuple_ops;

use crate::primitives::{self, integer, integer_hint, operand_hint};
use crate::{
  Diagnostic, Package, Span,
  ir::{Code, Function, Inst, Op, Program, PythonOp, Reg},
  resolve::{Constant, Environment, InterfaceRole, resolve},
  syntax::*,
  types::{Ty, TypeSize},
};
use context::{Column, Hint, Selector};
use contexts::{Handler, Transfer};
use data::ReadMode;
use generated::Generated;
use goo_runtime::{Operation, Primitive, Sequence};
use std::collections::BTreeMap;

pub(crate) use returns::infer_signatures;

type Result<T> = std::result::Result<T, Diagnostic>;

/// A package linked with only the selected tests as host entry points.
pub struct TestSuite {
  pub program: Program,
}

impl TestSuite {
  pub fn names(&self) -> impl Iterator<Item = &str> {
    self
      .program
      .functions
      .iter()
      .filter(|f| f.public)
      .map(|f| f.name.as_str())
  }
}

impl Package {
  pub fn check(&self) -> Result<Program> {
    check(&self.parse()?)
  }

  /// Inspect source types and the linked program from the same check.
  pub fn check_with_hir(&self) -> Result<(Program, crate::hir::Program)> {
    let module = self.parse()?;
    let mut hir = crate::hir::Program::default();
    let program = lower(resolve(&module)?, &module, Some((self, &mut hir)), None)
      .map_err(|e| module.trace_macro(e))?;
    Ok((program, hir))
  }

  /// Keep the verified SSA graph, source facts and backend code for inspection.
  pub fn check_with_mir(&self) -> Result<(Program, crate::hir::Program, crate::mir::Program)> {
    let module = self.parse()?;
    let mut hir = crate::hir::Program::default();
    let mut mir = crate::mir::Program::default();
    let program = lower(
      resolve(&module)?,
      &module,
      Some((self, &mut hir)),
      Some(&mut mir),
    )
    .map_err(|e| module.trace_macro(e))?;
    Ok((program, hir, mir))
  }

  pub fn test_suite(&self, filter: &str) -> Result<TestSuite> {
    let module = self.parse()?;
    let mut env = resolve(&module)?;
    env.entry = None;
    env.public_constants.clear();
    for sig in &mut env.functions {
      sig.public = sig.test && sig.name.value.contains(filter);
    }
    Ok(TestSuite {
      program: lower(env, &module, None, None).map_err(|e| module.trace_macro(e))?,
    })
  }
}

pub fn check(module: &Module) -> Result<Program> {
  lower(resolve(module)?, module, None, None).map_err(|e| module.trace_macro(e))
}

pub(crate) fn prelude_module(name: &str) -> Option<&'static str> {
  match name {
    "None" | "NoneType" | "NoneError" | "Option" | "Result" | "try" => Some("core"),
    _ if crate::resolve::prelude_type_key(name).is_some() => Some("core"),
    _ => Builder::operation_module(name),
  }
}

struct Declarations {
  functions: Vec<Function>,
  tile_specializations: BTreeMap<String, crate::tilelang::Kernel>,
  inference: Option<requirements::Inference>,
  inspection: Option<Box<inspect::Facts>>,
}

fn declarations(
  env: &Environment<'_>,
  helpers: Option<requirements::HelperEvidence>,
  inspect: bool,
) -> Result<Declarations> {
  let mut functions = Vec::new();
  let mut generated = Generated::with_defaults(env, helpers, inspect)?;
  for (id, sig) in env.functions.iter().enumerate() {
    generated.source(id);
    let result = if sig.implicit_python_result {
      &Ty::PythonDynamic
    } else {
      &sig.result
    };
    let mut b = Builder::new(env, &mut generated, sig.generics, Some(result.clone()));
    b.bind_inputs(id, sig)?;
    let value = match sig.binding {
      Some(FunctionBinding::Host(host)) => {
        let args = (1..=sig.params.len() as Reg).collect();
        b.value(sig.result.clone(), Op::Host(*host, args))
      }
      Some(FunctionBinding::Python(target)) => b.python_binding(target, sig)?,
      Some(FunctionBinding::Native {
        library,
        symbol,
        checked,
      }) => b.native_binding(library, symbol, *checked, sig)?,
      None => b.block(sig.body, Hint::returning(Some(result)), true)?,
    };
    if value.ty != Ty::Never {
      b.emit(Inst::Return(value.reg));
    }
    let mut function = Function {
      name: sig.name.value.clone(),
      span: sig.name.span,
      public: sig.public,
      target: sig.target,
      kernel: sig.kernel.is_some(),
      kernel_options: sig.kernel.unwrap_or_default(),
      params: sig.params.clone(),
      python_defaults: b.generated.python_defaults(env, id),
      python_method: sig.class_method() || sig.public && sig.python_method,
      python_error_formats: vec![],
      result_slots: vec![],
      hints: b.hints,
      parameter_labels: if (sig.public || sig.class_method()) && sig.kernel.is_none() {
        sig.labels(0)
      } else {
        vec![]
      },
      result: sig.result.clone(),
      locals: b.next,
      body: b.code,
    };
    b.generated.finish_bindings(
      env.functions.len(),
      id,
      &mut function,
      sig.bounds.len() + sig.inferred.keys.len() + sig.inferred.layouts.len(),
    );
    functions.push(function);
  }
  generated.finish(env)?;
  functions.extend(generated.functions);
  Ok(Declarations {
    functions,
    tile_specializations: generated.tile_specializations,
    inference: generated.inference,
    inspection: generated.inspection,
  })
}

fn lower(
  mut env: Environment<'_>,
  module: &Module,
  output: Option<(&Package, &mut crate::hir::Program)>,
  mir: Option<&mut crate::mir::Program>,
) -> Result<Program> {
  let mut pass = declarations(&env, None, output.is_some())?;
  if let Some(helpers) = pass.inference.take().unwrap().solve(&mut env)? {
    drop(pass);
    pass = declarations(&env, Some(helpers), output.is_some())?;
  }
  let mut functions = pass.functions;
  let env = &env;
  // The call-site distinction has no runtime representation. Include
  // generated default initializers and wrappers in the same lowering.
  let mut unannotated_function = None;
  for function in &mut functions {
    let arity = function.params.len();
    let python_export = function.python_export();
    for (index, ty) in function
      .params
      .iter_mut()
      .chain([&mut function.result])
      .enumerate()
    {
      if *ty == Ty::PythonDynamic {
        unannotated_function.get_or_insert_with(|| function.name.clone());
        *ty = Ty::PyObject;
      }
      if python_export
        && let std::borrow::Cow::Owned(repr) = env.transparent.host_type(ty, function.span)?
      {
        // Host conversion belongs to the export. Keep the nominal Goo
        // contract for MIR, including unused and destructured parameters.
        let declared = std::mem::replace(ty, repr);
        if index == arity {
          function.hints.declared_result = Some(Box::new(declared));
        } else {
          function.hints.record(index as Reg + 1, &declared);
        }
      }
    }
    if function.class_member().is_some() {
      python::check_method_abi(function)?;
    }
  }
  kernels::validate(&functions)?;
  crate::link::placement::validate(&mut functions)?;
  let mut program = Program {
    functions,
    tiles: module.tiles.clone(),
    tile_specializations: pass.tile_specializations,
    python_classes: env.python.classes.clone(),
    type_requirements: contracts::collect(env, module)?,
    entry: env.entry,
    python_imports: env.scopes.python_imports.clone(),
    unannotated_function,
    constants: env
      .public_constants
      .iter()
      .map(|&name| (name.to_owned(), env.constants[name].clone()))
      .collect(),
  };
  generated::python_errors(env, &mut program);
  let hir = output.map(|(pkg, hir)| {
    *hir = pass
      .inspection
      .unwrap()
      .program(pkg, env, &program.type_requirements);
    hir
  });
  let program = crate::link::link(program, env, hir, mir)?;
  native::validate(&program)?;
  Ok(program)
}

#[derive(Clone, Debug)]
struct Value {
  reg: Reg,
  ty: Ty,
}

impl Value {
  fn never() -> Self {
    // Diverging paths have no result and never read this register.
    Self {
      reg: 0,
      ty: Ty::Never,
    }
  }
}

#[derive(Clone)]
struct Binding {
  value: Value,
  mutable: bool,
  outer: bool,
}

struct Builder<'p, 'a> {
  env: &'p Environment<'a>,
  generated: &'p mut Generated,
  generics: &'a [Ident],
  ret: Option<Ty>,
  inferred: Option<Box<returns::Inferred>>,
  handler: Option<Box<Handler>>,
  python_owner: Option<String>,
  vars: BTreeMap<String, Binding>,
  // Slots are allocated on first use, even through another lambda.
  captures: BTreeMap<String, Reg>,
  tables: calls::MethodTables,
  next: Reg,
  spreads: BTreeMap<String, calls::SpreadField>,
  loops: Vec<loops::LoopFrame>,
  hints: crate::mir::Hints,
  code: Code,
}

impl<'p, 'a> Builder<'p, 'a> {
  fn new(
    env: &'p Environment<'a>,
    generated: &'p mut Generated,
    generics: &'a [Ident],
    ret: Option<Ty>,
  ) -> Self {
    Self {
      env,
      generated,
      generics,
      ret,
      inferred: None,
      handler: None,
      python_owner: None,
      vars: BTreeMap::new(),
      captures: BTreeMap::new(),
      tables: Default::default(),
      next: 1,
      spreads: BTreeMap::new(),
      loops: vec![],
      hints: Default::default(),
      code: vec![],
    }
  }

  fn new_reg(&mut self) -> Reg {
    let reg = self.next;
    self.next += 1;
    reg
  }

  fn emit(&mut self, inst: Inst) {
    self.code.push(inst);
  }

  fn op(&mut self, op: Op) -> Reg {
    let reg = self.new_reg();
    self.emit(Inst::Set(reg, op));
    reg
  }

  fn value(&mut self, ty: Ty, op: Op) -> Value {
    let reg = self.op(op);
    self.hints.record(reg, &ty);
    Value { reg, ty }
  }

  fn unit(&mut self) -> Value {
    self.value(Ty::NoneType, Op::Unit)
  }

  fn bind(&mut self, name: &Ident, mut value: Value, mutable: bool) {
    value.ty = value.ty.into_parameter_value();
    // A transparent pattern can bind a different type without extracting
    // a field. Give the payload a typed name in SSA. Immutable aliases
    // share the original storage when lowering.
    if let Some(input) = self.hints.get(value.reg)
      && input != &value.ty
      && self.env.transparent.get(input).is_some()
    {
      value.reg = self.op(Op::Copy(value.reg));
    }
    self.hints.record(value.reg, &value.ty);
    if name.value != "_" {
      self.vars.insert(
        name.local_key().into_owned(),
        Binding {
          value,
          mutable,
          outer: false,
        },
      );
    }
  }

  // Arguments occupy consecutive slots, including discarded positions.
  // Allocate every slot before a pattern can create projection registers.
  fn bind_parameters<'s>(
    &mut self,
    params: impl ExactSizeIterator<Item = (&'s Pattern, &'s Ty)>,
  ) -> Result<()> {
    let first = self.next;
    self.next += params.len() as Reg;
    for (offset, (pattern, ty)) in params.enumerate() {
      let value = Value {
        reg: first + offset as Reg,
        ty: ty.clone(),
      };
      if let PatternKind::Bind(name, false) = &pattern.value {
        self.bind(name, value, false);
      } else {
        self.hints.record(value.reg, ty);
        self.bind_pattern(pattern, traversal::Row::Item(value))?;
      }
    }
    Ok(())
  }

  fn param(&mut self, name: &Ident, ty: Ty) {
    let reg = self.new_reg();
    self.bind(name, Value { reg, ty }, false);
  }

  /// Emit into a nested code sequence, restoring lexical bindings afterwards.
  fn scoped<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> (Code, T) {
    let parent = std::mem::take(&mut self.code);
    let vars = self.vars.clone();
    let result = f(self);
    self.vars = vars;
    (std::mem::replace(&mut self.code, parent), result)
  }

  fn region<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<(Code, T)> {
    let (code, result) = self.scoped(f);
    Ok((code, result?))
  }

  fn ty(&self, ty: &Type) -> Result<Ty> {
    self.env.ty(ty, self.generics)
  }

  fn coerce(&mut self, value: Value, expected: Option<&Ty>, span: Span) -> Result<Value> {
    let Some(target) = expected else {
      return Ok(value);
    };
    if value.ty == *target || value.ty == Ty::Never {
      return Ok(value);
    }
    if value.ty.widens_exception_to(target) {
      return Ok(self.widen_exception(&value, target));
    }
    if matches!(target, Ty::Interface(..)) {
      return self.interface_value(value, target, span);
    }
    if *target == Ty::PythonDynamic {
      return self.dynamic_python_value(value, span);
    }
    if self.shares_dictionary_as(&value.ty, target, span) {
      return Ok(Value {
        ty: target.clone(),
        ..self.dynamic_python_value(value, span)?
      });
    }
    if value.ty.widens_python_to(target) {
      return Ok(Value {
        ty: target.clone(),
        ..value
      });
    }
    if value.ty == Ty::PyObject && target.python_reference() {
      return Ok(self.check_python_result(value.reg, target, format!("expected {target}")));
    }
    if let Ty::Union(members) = target
      && crate::types::fits_union(&value.ty, members)
    {
      if let Some([payload]) = target.present_members() {
        let op = if value.ty == Ty::NoneType {
          self.option_none(payload)
        } else {
          self.option_some(value.reg, payload)
        };
        return Ok(self.value(target.clone(), op));
      }
      if let Ty::Union(source) = &value.ty {
        return Ok(self.retag(value.reg, source, members));
      }
      let tag = crate::types::union_index(&value.ty, members).unwrap();
      let tag = self.op(Op::Int(tag as i32));
      return Ok(self.value(target.clone(), Op::Pack(vec![tag, value.reg])));
    }
    // Prefer a direct union member. Only one other alternative may
    // admit this payload, including the present arm of an optional enum.
    if let Some((member, repr)) = self.env.transparent.injection(target, &value.ty, span)? {
      let value = self.transparent_value(value, member, &repr, span)?;
      return self.coerce(value, Some(target), span);
    }
    let error = span.error(format!(
      "expected {}, found {}",
      self.type_label(target),
      self.type_label(&value.ty)
    ));
    if value.ty == Ty::Bytes && *target == Ty::ByteArray {
      return Err(error.help("Use `bytearray(value)` to copy an existing byte string."));
    }
    Err(error)
  }

  /// Widening and excluding a tested type can both move a member to
  /// another tag. Compare against the original tag to avoid double mapping.
  fn retag(&mut self, reg: Reg, source: &[Ty], target: &[Ty]) -> Value {
    let ty = Ty::Union(target.to_owned());
    let changes = source.iter().enumerate().filter_map(|(i, member)| {
      let j = crate::types::union_index(member, target)?;
      (i != j).then_some((i, j))
    });
    Value {
      reg: self.remap_tags(reg, changes),
      ty,
    }
  }

  fn remap_tags(&mut self, reg: Reg, changes: impl Iterator<Item = (usize, usize)>) -> Reg {
    let mut tags = None;
    for (i, j) in changes {
      let (old, new) = *tags.get_or_insert_with(|| {
        let old = self.op(Op::Field(reg, 0));
        (old, self.op(Op::Copy(old)))
      });
      let index = self.op(Op::Int(i as i32));
      let test = self.op(Op::Binary(Binary::Eq, old, index));
      self.emit(Inst::If(
        test,
        vec![Inst::Set(new, Op::Int(j as i32))],
        vec![],
      ));
    }
    if let Some((_, tag)) = tags {
      let payload = self.op(Op::Field(reg, 1));
      self.op(Op::Pack(vec![tag, payload]))
    } else {
      reg
    }
  }

  fn read(&mut self, ident: &Ident) -> Result<Value> {
    self.read_with_hint(ident, Hint::Value(None))
  }

  // Hoist captures ahead of control flow. The first use might be inside
  // an untaken branch. Both ends use the same deterministic field order.
  fn finish_captures(&mut self) -> Vec<String> {
    let captures = std::mem::take(&mut self.captures);
    if !captures.is_empty() {
      self.code = captures
        .values()
        .enumerate()
        .map(|(i, &reg)| Inst::Set(reg, Op::Field(0, i as u32 + 1)))
        .chain(std::mem::take(&mut self.code))
        .collect();
    }
    captures.into_keys().collect()
  }

  fn capture_values(&mut self, names: Vec<String>, span: Span) -> Result<Vec<Reg>> {
    names
      .into_iter()
      .map(|name| Ok(self.read(&Ident::from_local_key(name, span))?.reg))
      .collect()
  }

  fn read_with_hint(&mut self, ident: &Ident, hint: Hint<'_>) -> Result<Value> {
    let name = &ident.value;
    let key = ident.local_key();
    if let Some(binding) = self.vars.get(key.as_ref()).cloned() {
      if binding.outer {
        let reg = if let Some(&reg) = self.captures.get(key.as_ref()) {
          reg
        } else {
          let reg = self.new_reg();
          self.captures.insert(key.into_owned(), reg);
          reg
        };
        return Ok(Value {
          reg,
          ty: binding.value.ty,
        });
      }
      // Copy mutable reads before evaluating any later operands.
      if binding.mutable {
        return Ok(self.value(binding.value.ty, Op::Copy(binding.value.reg)));
      }
      return Ok(binding.value);
    }
    if let Some(field) = self.spreads.get_mut(name) {
      let value = field.value.clone();
      if let Some(pending) = field.pending.take() {
        self.emit_spread(*pending, ident.span)?;
      }
      return Ok(value);
    }
    if let Some(value) = self.env.constant(ident) {
      return Ok(self.literal(value.clone()));
    }
    if let Some(value) = self.python_import(ident) {
      return Ok(value);
    }
    if self.env.overloads(ident).is_some() {
      return self.function_value(ident, &[], hint);
    }
    let operation = self.prelude_name(ident);
    let result = if Self::builtin(&operation.value) {
      self.prelude_reference(&operation, calls::PreludeTarget::Function(&[]), hint)
    } else if let Some(error) = self.env.scopes.macro_as_value(ident) {
      return Err(error);
    } else {
      Err(ident.span.error(format!("unknown name `{name}`")))
    };
    result.map_err(|err| {
      self.env.scopes.suggest_import(err, name, |key| {
        self.env.constants.contains_key(key) || self.env.by_name.contains_key(key)
      })
    })
  }

  fn literal(&mut self, value: Constant) -> Value {
    let ty = Ty::from(value.kind());
    let op = match value {
      Constant::I32(n) => Op::Int(n),
      Constant::Str(s) => Op::Str(s),
      Constant::Bool(b) => Op::Bool(b),
      Constant::None => Op::Unit,
      value => Op::Scalar(value),
    };
    self.value(ty, op)
  }

  fn primitive(&mut self, op: Operation, a: Value, b: Option<Value>, span: Span) -> Result<Value> {
    let invalid = || {
      span.error(match &b {
        Some(b) => format!("invalid operands for {op:?}: {} and {}", a.ty, b.ty),
        None => format!("invalid operand for {op:?}: {}", a.ty),
      })
    };
    let lhs = a.ty.scalar().ok_or_else(invalid)?;
    let rhs = b
      .as_ref()
      .map(|v| v.ty.scalar().ok_or_else(invalid))
      .transpose()?;
    let operation = Primitive::new(op, lhs, rhs);
    let ty = operation.result().ok_or_else(invalid)?;
    // The operand has run already. Real inputs can reuse the original
    // register for identity operations, even for very large integers.
    match op {
      Operation::Real | Operation::Conjugate if lhs.real() => return Ok(a),
      Operation::Imag if lhs.real() => return Ok(self.literal(lhs.default_value())),
      Operation::Numerator if a.ty == Ty::Int => return Ok(a),
      Operation::Denominator => return Ok(self.literal(Constant::Int(1.into()))),
      Operation::IsInteger if lhs.integer() => return Ok(self.value(Ty::Bool, Op::Bool(true))),
      _ => {}
    }
    Ok(self.value(ty.into(), Op::Apply(operation, a.reg, b.map(|v| v.reg))))
  }

  fn expr(&mut self, expr: &Expr, expected: Option<&Ty>) -> Result<Value> {
    self.expr_at(expr, Hint::Value(expected), false)
  }

  // Only propagate tail position through expressions that forward the
  // enclosing function's result without doing any additional work.
  fn expr_at(&mut self, expr: &Expr, expected: Hint<'_>, tail: bool) -> Result<Value> {
    if let Hint::Ascribe(target) = expected {
      return self.ascribe(expr, target, expr.span);
    }
    let context = match expected {
      Hint::With
        if !matches!(
          expr.value,
          ExprKind::Block(_) | ExprKind::If(..) | ExprKind::Match(..)
        ) =>
      {
        return self.context_tail(expr);
      }
      Hint::Returning(ty) => self.return_hint(expr, ty),
      Hint::InferReturn => {
        if self.infer_constructor(expr)? {
          return Ok(Value::never());
        }
        self.inferred_hint(expr)
      }
      _ => expected,
    };
    let repr = match context {
      Hint::Value(Some(ty)) if transparent::literal(&expr.value) => {
        let target = match ty.present_members() {
          Some([item]) => item,
          _ => ty,
        };
        self.env.transparent.representation(target, expr.span)?
      }
      _ => None,
    };
    let literal = context::literal(&expr.value, repr.as_deref().or(context.known()));
    let fields = if literal.is_none() {
      self.shared_fields(expr)
    } else {
      None
    };
    let hint = match context {
      Hint::Value(Some(Ty::PythonDynamic)) if python::is_container_literal(expr) => {
        Hint::PythonLiteral(python::Literal::Boxed)
      }
      Hint::Value(_) => Hint::Value(literal.or(fields.as_ref())),
      Hint::Shape(ty @ Ty::Dict(..)) => self.lookup_shape(expr, ty),
      // Check a block's declarations first. An overloaded initializer
      // can establish the integer width needed by the tail expression.
      Hint::Octet if !matches!(expr.value, ExprKind::Block(_)) => {
        match related::Preview::new(self).byte_hint(expr) {
          Some(ty) => Hint::Value(Some(ty)),
          None => Hint::Octet,
        }
      }
      partial => partial,
    };
    let value = self.lower_expr(expr, hint, tail)?;
    self.require_type(&value.ty, expr.span)?;
    if let Some(handler) = &mut self.handler
      && matches!(context, Hint::Value(_))
      && matches!(expected, Hint::Returning(_) | Hint::InferReturn)
    {
      handler.returns_result |= returns::can_return_error(self.env, expr, &value.ty, expected);
    }
    let value = self.finish_value(value, expected, expr.span)?;
    self.hints.record(value.reg, &value.ty);
    if let Some(facts) = &mut self.generated.inspection {
      facts.coercion(expr, &value.ty, self.generics);
    }
    Ok(value)
  }

  // Integer hints choose a literal width. Enforce the target type only at
  // the boundary of the expression, so mixed operands retain their types.
  fn lower_expr(&mut self, expr: &Expr, hint: Hint<'_>, tail: bool) -> Result<Value> {
    use ExprKind as E;
    // Avoid the larger general expression frame for recursive constructs.
    // A shared Result keeps each frame small when nested guards re-enter
    // with the arm and its pattern projections still on the stack.
    let value = match &expr.value {
      E::Call(..) | E::NamedCall(..) => self
        .call_expr(expr, hint)
        .map(|input| self.materialize(input)),
      E::Match(subject, arms) => self.match_expr(subject, arms, hint, tail),
      E::List(_) | E::Tuple(_) | E::Dict(_) | E::Block(_) | E::Comprehension(..) => {
        if matches!(hint, Hint::Value(Some(Ty::Interface(..)))) {
          self.interface_literal(expr, hint, tail)
        } else {
          self.collection_literal(expr, hint, tail)
        }
      }
      E::Catch(inner, filter) => {
        self.catch_expression(inner, filter.as_deref(), hint.known(), None)
      }
      _ => self.non_call(expr, hint, tail),
    }?;
    TypeSize::default().include(&value.ty, expr.span)?;
    self.hints.record(value.reg, &value.ty);
    if let Some(facts) = &mut self.generated.inspection {
      facts.expression(expr, &value, self.generics, self.code.last());
    }
    Ok(value)
  }

  fn collection_literal(&mut self, expr: &Expr, hint: Hint<'_>, tail: bool) -> Result<Value> {
    use ExprKind as E;
    let span = expr.span;
    if let Hint::PythonLiteral(mode) = hint {
      return self.python_literal(expr, mode);
    }
    match &expr.value {
      E::List(items) => self.list(items, hint, span),
      E::Tuple(_) => self.tuple(expr, hint),
      E::Dict(items) => self.dict_literal(items, hint, span),
      E::Comprehension(output, generators) => self.comprehension(output, generators, hint, span),
      E::Block(block)
        if matches!(hint.known(), Some(Ty::Dict(..)))
          && block.stmts.is_empty()
          && block.tail.is_none() =>
      {
        self.construct_collection("dict", None, None, hint.known(), span)
      }
      E::Block(block) => self.block(block, hint, tail),
      _ => unreachable!(),
    }
  }

  fn non_call(&mut self, expr: &Expr, hint: Hint<'_>, tail: bool) -> Result<Value> {
    use ExprKind as E;
    let expected = hint.known();
    let span = expr.span;
    match &expr.value {
      E::Macro(_) | E::Capture(_) => Err(span.error("unexpanded macro expression")),
      E::Ascribe(inner, annotation) => self.ascribe(inner, &self.ty(annotation)?, span),
      E::Convert(inner, annotation) => self.explicit_conversion(inner, annotation, span),
      E::Int(n) => Ok(self.literal(integer(*n, expected, span)?)),
      E::Literal(v @ Constant::Bytes(_)) if primitives::byte_array_hint(expected) => {
        let bytes = self.literal(v.clone());
        self.build_buffer(bytes, true, span)
      }
      E::Literal(v) => Ok(self.literal(v.clone())),
      E::Bool(b) => Ok(self.value(Ty::Bool, Op::Bool(*b))),
      E::Str(s) => Ok(self.value(Ty::Str, Op::Str(s.clone()))),
      E::TilePlan(name) => Ok(self.value(Ty::PyObject, Op::TilePlan(name.clone()))),
      E::Interpolate(parts) => self.interpolate(parts),
      E::Var(ident) => self.read_with_hint(ident, hint),
      E::Selector(..) => Err(span.error("a function selector requires a call")),
      E::Specialize(base, types) => match &base.value {
        E::Var(name) => self.function_value(name, types, hint),
        E::Variant(path, name) => self.qualified_value(path, name, types, hint, span),
        E::Field(receiver, name) => self.field(receiver, name, types, hint),
        _ => Err(span.error("a specialized method needs a call")),
      },
      E::Block(_) | E::Tuple(_) | E::List(_) | E::Dict(_) | E::Comprehension(..) => unreachable!(),
      E::Loop(head, block) => self.loop_expression(head, block, hint),
      E::Unary(Unary::Neg, e)
        if !integer_hint(expected) && matches!(e.value, E::Int(2147483648)) =>
      {
        Ok(self.value(Ty::I32, Op::Int(i32::MIN)))
      }
      E::Unary(op, e) => {
        if let Some(operation) = op.primitive() {
          let inner = self.lower_expr(e, Hint::Value(operand_hint(e, expected)), false)?;
          if inner.ty.is_python() {
            Ok(self.python_value(PythonOp::Unary(*op, inner.reg)))
          } else if inner.ty == Ty::I32 {
            Ok(self.value(Ty::I32, Op::Unary(*op, inner.reg)))
          } else {
            self.primitive(operation, inner, None, span)
          }
        } else {
          let inner = self.expr(e, Some(&Ty::Bool))?;
          Ok(self.value(Ty::Bool, Op::Unary(*op, inner.reg)))
        }
      }
      E::Call(..) | E::NamedCall(..) => unreachable!(),
      E::Range(bounds) => self.range_expr(bounds),
      E::Binary(Binary::Add, ..) if tuple_ops::pack_width(&expr.value).is_some() => {
        self.tuple(expr, hint)
      }
      E::Binary(Binary::In, lhs, rhs) => self.membership(lhs, rhs, span),
      E::Binary(Binary::And | Binary::Or, ..) | E::Is(..) => {
        let (reg, _) = self.boolean(expr)?;
        Ok(Value { reg, ty: Ty::Bool })
      }
      // In a reflected operation the right operand can establish the
      // Python context for an empty or heterogeneous literal on the left.
      E::Binary(op, lhs, rhs)
        if python::is_container_literal(lhs)
          && related::Preview::new(self)
            .receiver(rhs)
            .is_some_and(|ty| ty.is_python()) =>
      {
        self.operands_from_right(*op, lhs, rhs, Hint::Value(None), span)
      }
      E::Binary(
        op @ (Binary::Eq
        | Binary::Ne
        | Binary::Lt
        | Binary::Le
        | Binary::Gt
        | Binary::Ge
        | Binary::BitOr
        | Binary::BitAnd
        | Binary::BitXor
        | Binary::Sub),
        lhs,
        rhs,
      ) => self.paired_expr(*op, lhs, rhs, hint, span),
      E::Binary(op, lhs, rhs) => self.arithmetic(*op, lhs, rhs, hint, span),
      E::Lambda(params, body) => self.lambda(params, body, hint, span),
      E::If(cond, yes, no) => self.branch(cond, yes, no.as_deref(), hint, tail),
      E::Match(..) | E::Catch(..) => unreachable!(),
      E::Try(inner, label) => self.propagate(inner, label.as_deref(), span),
      E::Safe(receiver, access) => self.safe_access(receiver, access, expected),
      E::Variant(path, name) => self.qualified_value(path, name, &[], hint, span),
      E::Record(name, fields, base) => self.record(name, fields, base.as_deref(), expected),
      E::Spread(_) => Err(span.error("`...` requires a positional argument")),
      E::Starred(_) => Err(span.error("dynamic argument expansion requires a Python call")),
      E::Set(items) => self.set_literal(items, expected, span),
      E::Field(base, name) => self.field(base, name, &[], hint),
      E::Slice(base, bounds) => {
        let input = self.slice(base, bounds, hint.shape(), span)?;
        Ok(self.materialize(input))
      }
      E::Axes(base, axes) => self.python_axes_read(base, axes, span),
      E::Index(base, index) => self.subscript(base, index, hint, span),
    }
  }

  fn binary(&mut self, op: Binary, a: Value, b: Value, span: Span) -> Result<Value> {
    use Binary::*;
    if python::arithmetic(op, &a.ty, &b.ty) {
      return self.python_binary(op, a, b, span);
    }
    let invalid = || {
      span.error(format!(
        "invalid operands for {op:?}: {} and {}",
        a.ty, b.ty
      ))
    };
    if matches!(op, Eq | Ne)
      && (matches!(a.ty, Ty::Union(_))
        || matches!(b.ty, Ty::Union(_))
        || a.ty == b.ty
          && matches!(
            a.ty,
            Ty::NoneType | Ty::List(_) | Ty::Tuple(_) | Ty::Struct(..) | Ty::Enum(..)
          ))
    {
      return self.structural_equality(op, a, b, span);
    }
    if matches!(op, Add | Mul) && (a.ty == Ty::Never || b.ty == Ty::Never) {
      return Ok(Value::never());
    }
    if op == Mul
      && matches!(
        (&a.ty, &b.ty),
        (Ty::NoneType, Ty::I32 | Ty::Int) | (Ty::I32 | Ty::Int, Ty::NoneType)
      )
    {
      return Err(invalid().help(
        "Empty parentheses are unit. To repeat a tuple containing unit, write `((),) * 2`.",
      ));
    }
    if op == Add && (matches!(a.ty, Ty::Tuple(_)) || matches!(b.ty, Ty::Tuple(_))) {
      return match (&a.ty, &b.ty) {
        (Ty::Tuple(_), Ty::Tuple(_)) => self.concat_tuples(a, b, span),
        (Ty::NoneType, _) | (_, Ty::NoneType) => Err(invalid().help(
          "Empty parentheses are unit. Both operands of tuple addition must be nonempty tuples.",
        )),
        (Ty::List(_), _) | (_, Ty::List(_)) => {
          Err(invalid().help(
            "For a list result, use `list(pair)` on a tuple whose fields have the same type.",
          ))
        }
        _ => Err(invalid().help("To add one field, write a single-item tuple such as `(item,)`.")),
      };
    }
    if matches!(a.ty, Ty::List(_)) || matches!(b.ty, Ty::List(_)) {
      return match (op, &a.ty, &b.ty) {
        (Add, Ty::List(_), Ty::List(_)) if a.ty == b.ty => {
          Ok(self.value(a.ty, Op::ListConcat(a.reg, b.reg)))
        }
        (Mul, Ty::List(_), Ty::I32 | Ty::Int) => self.repeat_list(a, b, span),
        (Mul, Ty::I32 | Ty::Int, Ty::List(_)) => self.repeat_list(b, a, span),
        _ => Err(invalid()),
      };
    }
    if let (Ty::Never, ty) | (ty, Ty::Never) = (&a.ty, &b.ty)
      && matches!(
        (op, ty),
        (BitOr | Eq | Ne, Ty::Dict(..))
          | (
            BitOr | BitAnd | BitXor | Sub | Eq | Ne | Lt | Le | Gt | Ge,
            Ty::Set(..)
          )
      )
    {
      return Ok(Value::never());
    }
    if matches!(a.ty, Ty::Dict(..) | Ty::Set(..)) {
      return self.collection_binary(op, a, b, span);
    }
    if a.ty == Ty::Range && b.ty == Ty::Range && matches!(op, Eq | Ne) {
      let result = self.value(
        Ty::Bool,
        Op::Sequence(Sequence::RangeEqual, vec![a.reg, b.reg]),
      );
      return Ok(if op == Eq {
        result
      } else {
        self.value(Ty::Bool, Op::Unary(Unary::Not, result.reg))
      });
    }
    if matches!(a.ty, Ty::ByteArray | Ty::MemoryView)
      || matches!(b.ty, Ty::ByteArray | Ty::MemoryView)
    {
      if op == Add && text::binary(&a.ty) && text::binary(&b.ty) {
        if a.ty == Ty::MemoryView {
          return Err(
            invalid()
              .help("Choose a result type on the left with `view.tobytes()` or `bytearray(view)`."),
          );
        }
        let concat = if b.ty == Ty::MemoryView {
          Op::ConcatView
        } else {
          Op::Concat
        };
        return Ok(self.value(a.ty, concat(a.reg, b.reg)));
      }
      if matches!(op, Eq | Ne | Lt | Le | Gt | Ge | Mul) {
        let array = op == Mul && (a.ty == Ty::ByteArray || b.ty == Ty::ByteArray);
        let (a, b) = (self.freeze(a), self.freeze(b));
        let result = self.binary(op, a, b, span)?;
        return if array {
          self.build_buffer(result, true, span)
        } else {
          Ok(result)
        };
      }
      return Err(invalid());
    }
    let operation = op.primitive().ok_or_else(invalid)?;
    if a.ty != b.ty {
      return self.primitive(operation, a, Some(b), span);
    }
    let ty = match (op, &a.ty) {
      (Add, Ty::Str | Ty::Bytes) => return Ok(self.value(a.ty, Op::Concat(a.reg, b.reg))),
      (Eq | Ne, Ty::Str | Ty::Bytes) => {
        let eq = self.value(Ty::Bool, Op::StrEqual(a.reg, b.reg));
        if op == Eq {
          return Ok(eq);
        }
        return Ok(self.value(Ty::Bool, Op::Unary(Unary::Not, eq.reg)));
      }
      (Eq | Ne, Ty::Bool | Ty::I32) | (Lt | Le | Gt | Ge, Ty::I32) => Ty::Bool,
      (Add | Sub | Mul | Div | Rem | BitAnd | BitOr | BitXor | Shl | Shr, Ty::I32) => Ty::I32,
      _ => return self.primitive(operation, a, Some(b), span),
    };
    Ok(self.value(ty, Op::Binary(op, a.reg, b.reg)))
  }
}
