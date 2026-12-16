use super::traversal::Input;
use super::*;
use crate::types::format_types;

mod builtins;
mod direct;
mod fallible;
mod ordering;
mod outcomes;
mod queries;
mod ranges;
mod search;
mod windows;

use crate::types::{Substitution, substitute};

impl Builder<'_, '_> {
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
    for (i, arg) in args.iter().enumerate() {
      let ty = self.ty(arg)?;
      size.include(&ty, arg.span)?;
      arguments.insert(i, ty);
    }
    Ok(arguments)
  }

  fn function_targets(&self, name: &Ident, args: &[Type]) -> Result<(Vec<usize>, Substitution)> {
    let ids = self.env.overloads(name).ok_or_else(|| {
      name
        .span
        .error(format!("unknown function `{}`", name.value))
    })?;
    if args.is_empty() {
      return Ok((ids.to_vec(), Substitution::new()));
    }
    if let [id] = ids {
      let slots = self.env.functions[*id].generics.len();
      return Ok((ids.to_vec(), self.type_arguments(name, args, slots)?));
    }
    let ids: Vec<_> = ids
      .iter()
      .copied()
      .filter(|&id| self.env.functions[id].generics.len() == args.len())
      .collect();
    if ids.is_empty() {
      return Err(name.span.error(format!(
        "no overload of `{}` takes {} type arguments",
        name.value,
        args.len()
      )));
    }
    Ok((ids, self.type_arguments(name, args, args.len())?))
  }

  pub(super) fn function_value(&mut self, name: &Ident, args: &[Type]) -> Result<Value> {
    let (id, ty) = self.function_type(name, args)?;
    Ok(self.value(ty, Op::Closure(id, vec![])))
  }

  pub(super) fn function_type(&self, name: &Ident, args: &[Type]) -> Result<(usize, Ty)> {
    if self.vars.contains_key(&name.value) || self.env.constant(name).is_some() {
      return Err(
        name
          .span
          .error("a local or constant cannot take type arguments"),
      );
    }
    let (ids, bound) = self.function_targets(name, args)?;
    let sig = &self.env.functions[ids[0]];
    if args.is_empty() && (ids.len() != 1 || !sig.generics.is_empty()) {
      return Err(
        name
          .span
          .error("use a direct call for an overloaded or generic function")
          .help("Use `name::<Type>` to select one generic function as a value."),
      );
    }
    if ids.len() != 1 {
      return Err(
        name
          .span
          .error(format!("ambiguous reference to `{}`", name.value))
          .help("Use a call with value arguments to select the overload."),
      );
    }
    let signature = Ty::function(sig.params.clone(), sig.result.clone());
    let ty = substitute(&signature, &bound, name.span)?.ok_or_else(|| {
      name
        .span
        .error("unresolved type arguments in function value")
    })?;
    Ok((ids[0], ty))
  }

  fn typed_collection(
    &mut self,
    name: &Ident,
    types: &[Type],
    args: &[Expr],
    prefix: Option<&Expr>,
    span: Span,
  ) -> Result<Value> {
    if !matches!(name.value.as_str(), "list" | "dict" | "set" | "frozenset") {
      return Err(
        name
          .span
          .error(format!("`{}` does not take type arguments", name.value)),
      );
    }
    if args.len() + usize::from(prefix.is_some()) > 1 {
      return Err(span.error(format!("{} takes zero or one argument", name.value)));
    }
    let bound = self.type_arguments(name, types, self.env.type_arity[&name.value])?;
    let ty = substitute(&self.env.types[&name.value], &bound, span)?
      .ok_or_else(|| span.error("unresolved type arguments in collection"))?;
    ty.validate(false, span)?;
    let input = prefix.or_else(|| args.first());
    let value = self.construct_collection(&name.value, input, None, Some(&ty), span)?;
    self.coerce(value, Some(&ty), span)
  }

  // Keep traversal calls uncollected until the caller decides whether
  // it needs a list value or can consume each row directly.
  pub(super) fn call_expr(&mut self, expr: &Expr, expected: Option<&Ty>) -> Result<Input> {
    use ExprKind as E;
    let span = expr.span;
    let mut labels = &[][..];
    let (callee, args, mut prefix) = match &expr.value {
      E::Call(callee, args) => {
        if let E::Variant(name, variant) = &callee.value {
          return self
            .variant(name, variant, args, expected, span)
            .map(Input::Value);
        }
        (callee.as_ref(), args.as_slice(), None)
      }
      E::NamedCall(call) => {
        labels = &call.named;
        (&call.callee, call.positional.as_slice(), None)
      }
      E::Binary(Binary::Pipe, lhs, rhs) => match &rhs.value {
        E::NamedCall(call) => {
          labels = &call.named;
          (&call.callee, call.positional.as_slice(), Some(lhs.as_ref()))
        }
        E::Call(callee, args) => (callee.as_ref(), args.as_slice(), Some(lhs.as_ref())),
        _ => (rhs.as_ref(), &[][..], Some(lhs.as_ref())),
      },
      _ => unreachable!("expected a call or a pipe"),
    };
    let (callee, types) = match &callee.value {
      ExprKind::Specialize(base, types) => (base.as_ref(), types.as_slice()),
      _ => (callee, &[][..]),
    };
    let name = match &callee.value {
      ExprKind::Var(name)
        if !self.vars.contains_key(&name.value) && self.env.constant(name).is_none() =>
      {
        Some(name)
      }
      ExprKind::Field(base, name)
        if prefix.is_none()
          && (self.env.overloads(name).is_some() || Self::builtin(&name.value)) =>
      {
        prefix = Some(base);
        Some(name)
      }
      _ => None,
    };
    if let Some(name) = name
      && self.env.overloads(name).is_some()
    {
      let inputs = prefix.into_iter().chain(args).collect();
      return self
        .direct(name, types, inputs, labels, expected, span)
        .map(Input::Value);
    }
    if let Some((label, _)) = labels.first() {
      if let Some(name) = name
        && !Self::builtin(&name.value)
      {
        return Err(
          name
            .span
            .error(format!("unknown function `{}`", name.value)),
        );
      }
      return Err(
        label
          .span
          .error("named arguments require a declared function")
          .help("Use positional arguments for built-ins, function values and enum constructors."),
      );
    }
    if let Some(name) = name {
      if Self::builtin(&name.value) {
        if !types.is_empty() {
          return self
            .typed_collection(name, types, args, prefix, span)
            .map(Input::Value);
        }
        let method = matches!(callee.value, E::Field(..));
        if primitives::ordering(&name.value) {
          return self
            .ordering_call(name, method, prefix, args, expected, span)
            .map(Input::Value);
        }
        if matches!(name.value.as_str(), "enumerate" | "zip" | "reversed") {
          return self.traversal_call(name, method, prefix, args, expected, span);
        }
        if Self::query_arity(&name.value).is_some() {
          return self.query_call(name, method, prefix, args, expected, span);
        }
        let prefix = prefix.map(|expr| self.expr(expr, None)).transpose()?;
        if method
          && let Some(base) = &prefix
          && let Some(field) = self.callable_field(base, name)
        {
          return self
            .invoke(field, vec![], name.span, None, args, span)
            .map(Input::Value);
        }
        return self
          .builtin_call(&name.value, args, prefix, expected, span)
          .map(Input::Value);
      }
      return Err(
        name
          .span
          .error(format!("unknown function `{}`", name.value)),
      );
    }
    if !types.is_empty() {
      return Err(
        callee
          .span
          .error("a local or field cannot take type arguments"),
      );
    }
    // The first formal supplies context even when the callee is a
    // function value. Run its code after the piped expression.
    let (callee_code, f) = if prefix.is_some() {
      self.region(|b| b.expr(callee, None))?
    } else {
      (vec![], self.expr(callee, None)?)
    };
    self
      .invoke(f, callee_code, callee.span, prefix, args, span)
      .map(Input::Value)
  }

  // Adding a built-in must preserve calls to a function stored on a record.
  pub(super) fn callable_field(&mut self, base: &Value, name: &Ident) -> Option<Value> {
    if !matches!(base.ty, Ty::Struct(..)) {
      return None;
    }
    let (index, ty @ Ty::Function(..)) = self.field_info(&base.ty, name).ok()? else {
      return None;
    };
    Some(self.value(ty, Op::Field(base.reg, index as u32)))
  }

  pub(super) fn invoke(
    &mut self,
    f: Value,
    callee_code: Code,
    callee_span: Span,
    prefix: Option<&Expr>,
    args: &[Expr],
    span: Span,
  ) -> Result<Value> {
    let Ty::Function(params, ret) = &f.ty else {
      return Err(callee_span.error(format!("cannot call a value of type {}", f.ty)));
    };
    let argc = args.len() + usize::from(prefix.is_some());
    arity(span, argc, params.len())?;
    let mut regs = Vec::new();
    if let Some(expr) = prefix {
      regs.push(self.expr(expr, Some(&params[0]))?.reg);
    }
    self.code.extend(callee_code);
    for arg in args {
      regs.push(self.expr(arg, Some(&params[regs.len()]))?.reg);
    }
    Ok(self.value((**ret).clone(), Op::Invoke(f.reg, regs)))
  }

  pub(super) fn lambda(
    &mut self,
    params: &[(Pattern, Option<Type>)],
    body: &Expr,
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
    patterns::lambda_bindings(params)?;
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
    let mut b = Builder::new(self.env, self.generated, self.generics, ret.clone());
    // Reserve every parameter position before unpacking any fields.
    let slots: Vec<_> = types.iter().map(|_| b.new_reg()).collect();
    for (((pattern, _), ty), reg) in params.iter().zip(&types).zip(slots) {
      b.bind_pattern(
        pattern,
        traversal::Row::Item(Value {
          reg,
          ty: ty.clone(),
        }),
      )?;
    }
    for (name, binding) in &self.vars {
      b.vars.entry(name.clone()).or_insert_with(|| Binding {
        value: binding.value.clone(),
        mutable: false,
        outer: true,
      });
    }
    let value = b.expr_at(body, Hint::Value(ret.as_ref()), ret.is_some())?;
    if value.ty != Ty::Never {
      b.emit(Inst::Return(value.reg));
    }
    let result = ret.unwrap_or(value.ty);
    let id = self.env.functions.len() + b.generated.functions.len();
    let ty = Ty::function(types.clone(), result.clone());
    // Hoist captured reads ahead of all branches. A first use in an
    // untaken branch must not leave a later read uninitialized.
    let body = b
      .captures
      .values()
      .enumerate()
      .map(|(i, &reg)| Inst::Set(reg, Op::Field(0, i as u32 + 1)))
      .chain(b.code)
      .collect();
    b.generated.functions.push(Function {
      name: format!("lambda{id}"),
      span,
      public: false,
      params: types,
      result,
      locals: b.next,
      body,
    });
    let captures = b
      .captures
      .into_keys()
      .map(|name| Ok(self.read(&span.at(name))?.reg))
      .collect::<Result<_>>()?;
    Ok(self.value(ty, Op::Closure(id, captures)))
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
