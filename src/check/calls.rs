use super::traversal::Input;
use super::*;
use crate::{resolve::unique, types::format_types};

mod builtins;
mod ordering;
mod outcomes;
mod queries;
mod ranges;
mod search;
mod windows;

use crate::types::{Substitution, accepts, covers, infer, substitute};

struct Candidate<'a> {
  id: usize,
  formal: &'a [Ty],
  params: Vec<Ty>,
  result: Ty,
}

impl Candidate<'_> {
  fn better_than(&self, other: &Self) -> bool {
    covers(other.formal, self.formal) && !covers(self.formal, other.formal)
  }
}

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
    let (callee, args, mut prefix) = match &expr.value {
      E::Call(callee, args) => {
        if let E::Variant(name, variant) = &callee.value {
          return self
            .variant(name, variant, args, expected, span)
            .map(Input::Value);
        }
        (callee.as_ref(), args.as_slice(), None)
      }
      E::Binary(Binary::Pipe, lhs, rhs) => match &rhs.value {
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
    if let Some(name) = name {
      if self.env.overloads(name).is_some() {
        return self
          .direct(name, types, args, prefix, span)
          .map(Input::Value);
      }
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

  fn direct(
    &mut self,
    name: &Ident,
    types: &[Type],
    args: &[Expr],
    prefix: Option<&Expr>,
    span: Span,
  ) -> Result<Value> {
    let argc = args.len() + usize::from(prefix.is_some());
    let (ids, specified) = self.function_targets(name, types)?;
    let candidates = ids
      .iter()
      .copied()
      .filter(|&i| self.env.functions[i].params.len() == argc)
      .collect::<Vec<_>>();
    if candidates.is_empty() {
      if ids.len() == 1 {
        arity(span, argc, self.env.functions[ids[0]].params.len())?;
      }
      return Err(span.error(format!(
        "no overload of `{}` takes {argc} arguments",
        name.value
      )));
    }
    // With a unique arity, propagate contextual types into lambdas and list
    // literals. No candidate can influence checking of a competing call.
    let hint = (candidates.len() == 1).then(|| &self.env.functions[candidates[0]].params);
    let mut values = Vec::new();
    let mut bound = specified.clone();
    for arg in prefix.into_iter().chain(args) {
      let formal = hint.map(|ts| &ts[values.len()]);
      let ty = formal
        .map(|t| substitute(t, &bound, arg.span))
        .transpose()?
        .flatten();
      // Earlier arguments can fix all lambda inputs before the callback's
      // result is known. Preserve that context and infer the result normally.
      let value = if ty.is_none()
        && let Some(Ty::Function(inputs, _)) = formal
        && let ExprKind::Lambda(params, body) = &arg.value
      {
        let inputs = inputs
          .iter()
          .map(|t| substitute(t, &bound, arg.span))
          .collect::<Result<Option<Vec<_>>>>()?;
        self.lift(params, body, inputs.as_deref(), None, arg.span)?
      } else {
        self.expr(arg, ty.as_ref())?
      };
      if specified.is_empty()
        && let Some(t) = formal
      {
        infer(t, &value.ty, &mut bound);
      }
      values.push(value);
    }
    let actual: Vec<_> = values.iter().map(|v| v.ty.clone()).collect();
    let mut viable = Vec::new();
    'candidate: for id in candidates {
      let sig = &self.env.functions[id];
      let mut bound = specified.clone();
      if specified.is_empty() {
        for (param, a) in sig.params.iter().zip(&actual) {
          if a != &Ty::Never && !accepts(param, a, &mut bound) {
            continue 'candidate;
          }
        }
      }
      let Some(result) = substitute(&sig.result, &bound, span)? else {
        continue;
      };
      let mut params = vec![];
      for (p, a) in sig.params.iter().zip(&actual) {
        let Some(ty) = substitute(p, &bound, span)? else {
          continue 'candidate;
        };
        // Explicit arguments may themselves refer to caller parameters.
        // Those are fixed types here, never variables of this overload.
        if !specified.is_empty()
          && *a != Ty::Never
          && ty != *a
          && !matches!(&ty, Ty::Union(ts) if crate::types::fits_union(a, ts))
        {
          continue 'candidate;
        }
        params.push(ty);
      }
      viable.push(Candidate {
        id,
        formal: &sig.params,
        params,
        result,
      });
    }
    let mut best = viable
      .iter()
      .filter(|c| !viable.iter().any(|other| other.better_than(c)));
    let Some(selected) = best.next() else {
      return Err(span.error(format!(
        "no matching overload of `{}` for ({})",
        name.value,
        format_types(&actual, ", ")
      )));
    };
    if best.next().is_some() {
      return Err(span.error(format!(
        "ambiguous call to `{}` for ({})",
        name.value,
        format_types(&actual, ", ")
      )));
    }
    let args = values
      .into_iter()
      .zip(&selected.params)
      .map(|(v, t)| Ok(self.coerce(v, Some(t), span)?.reg))
      .collect::<Result<_>>()?;
    Ok(self.value(selected.result.clone(), Op::Call(selected.id, args)))
  }

  pub(super) fn lambda(
    &mut self,
    params: &[(Ident, Option<Type>)],
    body: &Expr,
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
    let (hints, ret) = match expected {
      Some(Ty::Function(ts, ret)) => (Some(ts.as_slice()), Some(ret.as_ref().clone())),
      _ => (None, None),
    };
    self.lift(params, body, hints, ret, span)
  }

  fn lift(
    &mut self,
    params: &[(Ident, Option<Type>)],
    body: &Expr,
    hints: Option<&[Ty]>,
    ret: Option<Ty>,
    span: Span,
  ) -> Result<Value> {
    if let Some(types) = hints {
      arity(span, params.len(), types.len())?;
    }
    unique(
      params
        .iter()
        .map(|(name, _)| name)
        .filter(|n| n.value != "_"),
      "lambda parameter",
    )?;
    let mut types = Vec::new();
    for (i, (name, annotation)) in params.iter().enumerate() {
      let expected = hints.map(|ts| &ts[i]);
      let ty = if let Some(ty) = annotation {
        self.ty(ty)?
      } else if let Some(ty) = expected {
        ty.clone()
      } else {
        return Err(
          name
            .span
            .error(format!("cannot infer the type of `{}`", name.value))
            .help("Use a typed lambda such as `(x: i32) => x + 1`."),
        );
      };
      if let Some(expected) = expected
        && *expected != ty
      {
        return Err(name.span.error(format!("expected {expected}, found {ty}")));
      }
      types.push(ty);
    }
    let mut b = Builder::new(self.env, self.generated, self.generics, ret.clone());
    for ((n, _), ty) in params.iter().zip(&types) {
      b.param(n, ty.clone());
    }
    for (name, binding) in &self.vars {
      b.vars.entry(name.clone()).or_insert_with(|| Binding {
        value: binding.value.clone(),
        mutable: false,
        outer: true,
      });
    }
    let value = b.expr_at(body, ret.as_ref(), ret.is_some())?;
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
