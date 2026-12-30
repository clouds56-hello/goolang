use super::traversal::Input;
use super::*;
use crate::types::format_types;

mod bounds;
mod buffers;
mod builtins;
mod columns;
mod constructors;
mod direct;
mod extend;
mod fallible;
mod get;
mod hex;
mod integer_bytes;
mod interfaces;
mod iteration;
mod keyed_updates;
mod ordering;
mod outcomes;
mod prelude;
mod projections;
mod protocol;
mod queries;
mod ranges;
mod references;
mod removal;
mod search;
mod set_relations;
mod spread;
mod targets;
mod uniform;
mod updates;
mod using;
mod values;
mod windows;

pub(super) use bounds::MethodTables;
pub(super) use spread::{SpreadField, field_name};
pub(super) use uniform::Call;
use uniform::{Lookup, Member, check_value_args};

pub(super) use keyed_updates::empty_braces;
pub(super) use prelude::{PreludeArguments, PreludeTarget};
pub(super) use protocol::ProtocolTarget;
pub(super) use references::Reference;
pub(super) use set_relations::SetRelation;
pub(super) use targets::Targets;

use crate::types::{Substitution, substitute};

// When an empty collection needs a type from a computed operand,
// check that operand once and put its code in the original position.
struct Argument<'e> {
  expr: &'e Expr,
  saved: Option<(Code, Value)>,
}

impl<'e> Argument<'e> {
  fn new(expr: &'e Expr) -> Self {
    Self { expr, saved: None }
  }

  fn infer(&mut self, b: &mut Builder<'_, '_>, slot: &mut Ty) -> Result<()> {
    self.infer_with(b, slot, None)
  }

  fn infer_with(
    &mut self,
    b: &mut Builder<'_, '_>,
    slot: &mut Ty,
    context: Option<Hint<'_>>,
  ) -> Result<()> {
    if !related::usable_hint(slot) {
      let hint = context.unwrap_or_else(|| Hint::data(slot));
      let saved = b.region(|b| b.expr_at(self.expr, hint, false))?;
      *slot = saved.1.ty.clone();
      self.saved = Some(saved);
    }
    Ok(())
  }

  fn emit(self, b: &mut Builder<'_, '_>) -> Option<Value> {
    let (code, value) = self.saved?;
    b.code.extend(code);
    Some(value)
  }

  fn read(self, b: &mut Builder<'_, '_>, hint: Option<&Ty>) -> Result<Value> {
    let expr = self.expr;
    match self.emit(b) {
      Some(value) => b.coerce(value, hint, expr.span),
      None => b.expr(expr, hint),
    }
  }
}

// A dot supplies a leading expression. Resolving a possible receiver
// may already have produced its value, or its type during a preview.
pub(super) struct Arguments<'e, T = Value> {
  pub prefix: Option<&'e Expr>,
  pub positional: &'e [Expr],
  pub named: &'e [(Ident, Expr)],
  pub first: Option<T>,
}

impl<'e, T> Arguments<'e, T> {
  pub(super) fn new(
    prefix: Option<&'e Expr>,
    positional: &'e [Expr],
    named: &'e [(Ident, Expr)],
    first: Option<T>,
  ) -> Self {
    Self {
      prefix,
      positional,
      named,
      first,
    }
  }

  pub(super) fn positional_inputs(&self) -> Vec<&'e Expr> {
    self.prefix.into_iter().chain(self.positional).collect()
  }
}

pub(super) fn missing_type(span: Span) -> Diagnostic {
  span
    .error("cannot infer this type argument")
    .help("Replace `_` with a type or supply a type annotation for the expression.")
}

fn placeholder(ty: &Type) -> bool {
  matches!(&ty.value, TypeKind::Named(name, args) if name == "_" && args.is_empty())
}

impl Builder<'_, '_> {
  // A generic named `_` already denotes a type in its declaration.
  // Only an unbound, whole argument in an expression or a local
  // dictionary annotation is a hole.
  pub(super) fn partial_types(&self, args: &[Type]) -> bool {
    args.iter().any(placeholder) && !self.generics.iter().any(|param| param.value == "_")
  }

  pub(super) fn open_types(&self, args: &[Type]) -> bool {
    args.is_empty() || self.partial_types(args)
  }

  pub(super) fn type_arguments(
    &self,
    name: &Ident,
    args: &[Type],
    slots: usize,
  ) -> Result<Substitution> {
    if args.len() != slots {
      let noun = if slots == 1 { "argument" } else { "arguments" };
      return Err(name.span.error(format!(
        "`{}` expects {slots} type {noun}, found {}",
        name.value,
        args.len()
      )));
    }
    let mut arguments = Substitution::new();
    let mut size = TypeSize::default();
    let partial = self.partial_types(args);
    for (i, arg) in args.iter().enumerate() {
      if partial && placeholder(arg) {
        continue;
      }
      let ty = self.ty(arg)?;
      size.include(&ty, arg.span)?;
      arguments.insert(i, ty);
    }
    Ok(arguments)
  }

  pub(super) fn function_value(
    &mut self,
    name: &Ident,
    args: &[Type],
    hint: Hint<'_>,
  ) -> Result<Value> {
    if self.vars.contains_key(name.local_key().as_ref()) || self.env.constant(name).is_some() {
      return Err(
        name
          .span
          .error("a local or constant cannot take type arguments"),
      );
    }
    let operation = self.prelude_name(name);
    if !args.is_empty() && Self::builtin(&operation.value) && self.env.overloads(name).is_none() {
      return self.prelude_reference(&operation, PreludeTarget::Function(args), hint);
    }
    self
      .function_targets(name, args)?
      .value(self, name, None, hint)
  }

  pub(super) fn qualified_value(
    &mut self,
    path: &TypePath,
    name: &Ident,
    types: &[Type],
    hint: Hint<'_>,
    span: Span,
  ) -> Result<Value> {
    if path.args.is_empty()
      && types.is_empty()
      && self.python_static_owner(&path.name, name).is_some()
    {
      let class = self.python_import(&path.name).unwrap();
      return Ok(self.python_attribute(&class, name, Ty::PyObject));
    }
    if let Some(builtin) = self.builtin_member(path, name, types)? {
      return self.prelude_reference(name, PreludeTarget::Member(path, builtin), hint);
    }
    if let Some(targets) = self.associated_targets(path, name, types)? {
      return targets.value(self, name, None, hint);
    }
    if !types.is_empty() {
      return Err(
        name
          .span
          .error("put enum type arguments before the variant name"),
      );
    }
    self.variant(path, name, &[], hint.known(), span)
  }

  // Keep traversal calls uncollected until the caller decides whether
  // it needs a list value or can consume each row directly.
  pub(super) fn call_expr(&mut self, expr: &Expr, hint: Hint<'_>) -> Result<Input> {
    let site = expr.value.call_site().expect("expected a call");
    if site.has_spread() {
      return self.spread_call(site, hint, expr.span);
    }
    self.call_site(site, hint, expr.span)
  }

  fn call_site(&mut self, site: CallSite<'_>, hint: Hint<'_>, span: Span) -> Result<Input> {
    let expected = hint.known();
    let CallSite {
      callee,
      types,
      positional: args,
      named: labels,
    } = site;
    if let Some((class, name, owner)) = self.python_static_call(&callee.value, None) {
      let class = self.python_import(class).unwrap();
      let function = self.python_attribute(&class, name, Ty::PyObject);
      return self
        .python_call(
          function,
          None,
          args,
          labels,
          types,
          python::Site::Method(&owner, name),
        )
        .map(Input::Value);
    }
    let Some(CallName {
      name,
      prefix,
      uniform,
    }) = callee.value.call_name()
    else {
      return self
        .qualified_or_value_call(site, hint, span)
        .map(Input::Value);
    };
    if prefix.is_none() && name.value == "super" && self.python_owner.is_some() {
      if !args.is_empty() || !labels.is_empty() || !types.is_empty() {
        return Err(
          name
            .span
            .error("use `super()` without arguments in a Python method"),
        );
      }
      return self.python_super(name.span).map(Input::Value);
    }
    // Read a qualified Python attribute before its arguments. A qualified
    // call never selects a method on its first argument.
    if prefix.is_none() && matches!(self.env.scopes.python_name(name), Some((_, Some(_)))) {
      let function = self.read(name)?;
      return self
        .python_call(
          function,
          None,
          args,
          labels,
          types,
          python::Site::Name(name),
        )
        .map(Input::Value);
    }
    let mut call = Call {
      name,
      prefix,
      types,
      args,
      labels,
      span,
      member: None,
    };
    let lookup = self.lookup_call(name);
    if !uniform && lookup == Lookup::Missing {
      return Err(self.env.unknown_function(name));
    }
    if uniform && let Some((first, rest)) = call.split() {
      match self.member_lookup(first, &call, lookup)? {
        Member::Absent => {}
        Member::Check => call.member = Some(name),
        Member::Infer(targets) => {
          let inputs = Arguments::new(Some(first), rest, labels, None);
          return self
            .direct(name, targets, inputs, expected, span)
            .map(Input::Value);
        }
      }
    }
    let operation;
    if lookup == Lookup::Prelude {
      operation = self.prelude_name(name);
      call.name = &operation;
      if let Some(facts) = &mut self.generated.inspection {
        facts.builtin(name, &operation);
      }
      if types.is_empty() && labels.is_empty() {
        return self.prelude(&call, hint);
      }
    }
    self.uniform(&call, lookup, expected).map(Input::Value)
  }

  // Keep associated targets and function values off the stack while
  // checking arguments to ordinary name and receiver calls.
  fn qualified_or_value_call(
    &mut self,
    site: CallSite<'_>,
    hint: Hint<'_>,
    span: Span,
  ) -> Result<Value> {
    let CallSite {
      callee,
      types,
      positional: args,
      named: labels,
    } = site;
    let expected = hint.known();
    if let ExprKind::Variant(path, member) = &callee.value {
      if let Some(builtin) = self.builtin_member(path, member, types)? {
        if !labels.is_empty()
          && matches!(builtin, crate::resolve::BuiltinMember::PythonNamedCallback)
        {
          arity(span, args.len(), 1)?;
          return self.python_callback(&args[0], true, labels);
        }
        if let Some((label, _)) = labels.first() {
          return Err(
            label
              .span
              .error("named arguments require a declared function"),
          );
        }
        return self.builtin_member_call(path, builtin, args, hint, span);
      }
      if let Some(targets) = self.associated_targets(path, member, types)? {
        let inputs = Arguments::new(None, args, labels, None);
        return self.direct(member, targets, inputs, expected, span);
      }
      if !types.is_empty() {
        return Err(
          member
            .span
            .error("put enum type arguments before the variant name"),
        );
      }
      if labels.is_empty() {
        return self.variant(path, member, args, expected, span);
      }
      check_value_args(callee.span, types, labels)?;
    }
    let f = self.expr(callee, None)?;
    if f.ty.is_python() {
      return self.python_call(
        f,
        None,
        args,
        labels,
        types,
        python::Site::Value(callee.span),
      );
    }
    check_value_args(callee.span, types, labels)?;
    self.invoke(f, callee.span, None, args, span)
  }

  fn invoke(
    &mut self,
    f: Value,
    callee_span: Span,
    first: Option<Value>,
    args: &[Expr],
    span: Span,
  ) -> Result<Value> {
    let Ty::Function(params, ret) = &f.ty else {
      return Err(callee_span.error(format!("cannot call a value of type {}", f.ty)));
    };
    arity(
      span,
      args.len() + usize::from(first.is_some()),
      params.len(),
    )?;
    let mut regs = Vec::with_capacity(params.len());
    if let Some(input) = first {
      regs.push(self.coerce(input, Some(&params[0]), callee_span)?.reg);
    }
    for arg in args {
      regs.push(self.expr(arg, Some(&params[regs.len()]))?.reg);
    }
    Ok(self.value((**ret).clone(), Op::Invoke(f.reg, regs)))
  }

  pub(super) fn lambda(
    &mut self,
    params: &[(Pattern, Option<Type>)],
    body: &LambdaBody,
    hint: Hint<'_>,
    span: Span,
  ) -> Result<Value> {
    let ret = match hint {
      Hint::Value(Some(Ty::Function(types, result))) => {
        arity(span, params.len(), types.len())?;
        Some(result.as_ref().clone())
      }
      Hint::Callback(types, result) => {
        arity(span, params.len(), types.len())?;
        result.cloned()
      }
      _ => None,
    };
    crate::resolve::Parameters::Lambda.bindings(self.env, params)?;
    let mut types = Vec::new();
    for (i, (pattern, annotation)) in params.iter().enumerate() {
      let expected = match hint {
        Hint::Value(Some(Ty::Function(types, _))) => Some(&types[i]),
        Hint::Callback(types, _) => types[i].as_ref(),
        _ => None,
      };
      let ty = if let Some(ty) = annotation {
        self.ty(ty)?
      } else if let Some(ty) = expected {
        ty.clone()
      } else {
        let error = match &pattern.value {
          PatternKind::Bind(name, _) => name
            .span
            .error(format!("cannot infer the type of `{}`", name.value))
            .help("Use a typed lambda such as `(x: i32) => x + 1`."),
          _ => pattern
            .span
            .error("cannot infer the input type of this lambda pattern")
            .help("Annotate the whole input, for example `((x, y): (i32, i32)) => x + y`."),
        };
        return Err(error);
      };
      if let Some(expected) = expected
        && *expected != ty
      {
        return Err(
          pattern
            .span
            .error(format!("expected {expected}, found {ty}")),
        );
      }
      types.push(ty);
    }
    let mut ret = if let LambdaBody::Block { result, .. } = body {
      let ty = self.ty(result)?;
      if let Some(expected) = ret
        && expected != ty
      {
        return Err(
          result
            .span
            .error(format!("expected {expected}, found {ty}")),
        );
      }
      Some(ty)
    } else {
      ret
    };
    if ret.is_none()
      && let LambdaBody::Expression(expr) = body
      && let kind = generated::references::expr_propagation(expr)
      && kind != generated::references::Propagation::None
    {
      let probing = self.generated.result_probe.is_some();
      let mut temporary;
      let generated = if probing {
        &mut *self.generated
      } else {
        temporary = Generated::for_results();
        &mut temporary
      };
      let mut b = Builder::new(self.env, generated, self.generics, None);
      b.bind_lambda(params, &types, &self.vars)?;
      b.inferred = Some(Box::default());
      let checked = b.expr_at(expr, Hint::InferReturn, true);
      let inferred = b.inferred.unwrap();
      let required = inferred.propagates || kind == generated::references::Propagation::Direct;
      if required || probing {
        checked?;
        if probing {
          // A plain cleanup needs no second visit inside a probe. Doing
          // both visits here would double the work at every nested lambda.
          return Ok(Value {
            reg: 0,
            ty: Ty::function(types, inferred.lambda_result(span, required)?),
          });
        }
        ret = Some(inferred.result(span)?);
      }
    }
    let mut b = Builder::new(self.env, self.generated, self.generics, ret.clone());
    b.bind_lambda(params, &types, &self.vars)?;
    let output = Hint::returning(ret.as_ref());
    let value = match body {
      LambdaBody::Expression(expr) => b.expr_at(expr, output, ret.is_some())?,
      LambdaBody::Block { body, .. } => b.block(body, output, true)?,
    };
    if value.ty != Ty::Never {
      b.emit(Inst::Return(value.reg));
    }
    let result = ret.unwrap_or(value.ty);
    let id = self.env.functions.len() + b.generated.functions.len();
    let ty = Ty::function(types.clone(), result.clone());
    let names = b.finish_captures();
    b.generated.functions.push(Function {
      name: "$lambda".into(),
      span,
      public: false,
      target: None,
      kernel: false,
      kernel_options: Default::default(),
      parameter_labels: vec![],
      python_defaults: Default::default(),
      python_method: false,
      python_error_formats: vec![],
      result_slots: vec![],
      hints: b.hints,
      params: types,
      result,
      locals: b.next,
      body: b.code,
    });
    let captures = self.capture_values(names, span)?;
    Ok(self.value(ty, Op::Closure(id, captures)))
  }

  fn bind_lambda(
    &mut self,
    params: &[(Pattern, Option<Type>)],
    types: &[Ty],
    outer: &BTreeMap<String, Binding>,
  ) -> Result<()> {
    self.bind_parameters(params.iter().map(|(pattern, _)| pattern).zip(types))?;
    for (name, binding) in outer {
      self.vars.entry(name.clone()).or_insert_with(|| Binding {
        value: binding.value.clone(),
        mutable: false,
        outer: true,
      });
    }
    Ok(())
  }
}

fn arity(span: Span, got: usize, expected: usize) -> Result<()> {
  if got == expected {
    Ok(())
  } else {
    let noun = if expected == 1 {
      "argument"
    } else {
      "arguments"
    };
    Err(span.error(format!("expected {expected} {noun}, found {got}")))
  }
}
