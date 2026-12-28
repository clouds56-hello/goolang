//! A callback can supply the input type of an empty list and the result
//! type of a related lookup. Keep analysis in the current preview budget.

use super::*;

impl Preview<'_, '_, '_> {
  // A reference awaiting context has a known outer category. It cannot
  // own a method, so an unrelated method on another type must not force
  // evaluation before the lexical consumer supplies its callback type.
  pub(super) fn reference_value(
    &mut self,
    name: &Ident,
    targets: calls::Targets<'_>,
    kind: calls::Reference,
    inputs: Option<&[&Ty]>,
  ) -> Option<Ty> {
    self.remaining = self.remaining.checked_sub(targets.choices.len())?;
    if targets.fixed() && !inputs.is_some_and(|i| targets.dynamic_reference(self.builder, i)) {
      return Some(
        targets
          .reference(self.builder, name, kind, Hint::Value(None))
          .ok()?
          .ty,
      );
    }
    let Some(inputs) = inputs else {
      return self.checking_receiver.then_some(Ty::Never);
    };
    for ty in inputs {
      self.charge(ty)?;
    }
    targets.preview_reference(self.builder, name, kind, inputs)
  }

  pub(super) fn reference_expr(
    &mut self,
    expr: &Expr,
    locals: Option<&Scope<'_>>,
    inputs: Option<&[&Ty]>,
  ) -> Option<Ty> {
    use ExprKind as E;
    use data::Selection;
    let (base, types) = match &expr.value {
      E::Specialize(base, types) => (&base.value, types.as_slice()),
      expr => (expr, &[][..]),
    };
    match base {
      E::Var(name) => {
        if let Some(ty) = self.variable(name, locals?) {
          return types.is_empty().then_some(ty);
        }
        let operation = self.builder.prelude_name(name);
        if Builder::builtin(&operation.value) && self.builder.env.overloads(name).is_none() {
          return self.prelude_reference(&operation, calls::PreludeTarget::Function(types), inputs);
        }
        let targets = self.builder.function_targets(name, types).ok()?;
        self.reference_value(name, targets, calls::Reference::Function, inputs)
      }
      E::Variant(path, name) => self.qualified(path, name, types, None, locals, inputs),
      E::Field(receiver, name) => {
        let ty = self.expr(receiver, locals)?;
        match self
          .builder
          .value_member(&ty, name, data::MemberSite::Read(types))
          .ok()?
        {
          Selection::PythonAttribute(ty)
          | Selection::Interface(_, ty)
          | Selection::Field(_, ty)
          | Selection::Sequence(_, ty)
          | Selection::Numeric(_, ty) => Some(ty),
          Selection::Exception(_) => Some(Ty::Str),
          Selection::Property(method) => Some(method.result),
          Selection::Method(targets) => {
            self.reference_value(name, targets, calls::Reference::BoundMethod, inputs)
          }
        }
      }
      _ => None,
    }
  }

  // Reuse the ordinary result preview with synthetic locals. The name
  // has already resolved to the prelude, so skip receiver lookup.
  pub(super) fn prelude_reference(
    &mut self,
    name: &Ident,
    target: calls::PreludeTarget<'_>,
    inputs: Option<&[&Ty]>,
  ) -> Option<Ty> {
    let Some(inputs) = inputs else {
      return self.checking_receiver.then_some(Ty::Never);
    };
    let mut size = TypeSize::default();
    for ty in inputs {
      self.charge(ty)?;
      if incomplete(ty) {
        return None;
      }
      size.include(ty, name.span).ok()?;
    }
    let params = calls::PreludeArguments::new(name.span, inputs.len());
    let locals = params
      .names
      .iter()
      .zip(inputs)
      .map(|(arg, ty)| (arg.local_key(), LocalType::borrowed(ty, false)))
      .collect();
    let result = match target {
      calls::PreludeTarget::Function([]) => {
        self.prelude_result(name, params.args.split_first(), None, Some(&locals))
      }
      calls::PreludeTarget::Function(types) => {
        self.typed_collection_result(name, types, params.args.split_first(), None, Some(&locals))
      }
      calls::PreludeTarget::Member(path, builtin) => {
        self.builtin_result(path, builtin, &params.args, Some(&locals))
      }
    }?;
    self.charge(&result)?;
    size.include(&result, name.span).ok()?;
    Some(Ty::function(
      inputs.iter().copied().cloned().collect(),
      result,
    ))
  }

  fn declared_result(&mut self, result: &Type) -> Option<Ty> {
    let ty = self.builder.ty(result).ok()?;
    self.charge(&ty)?;
    Some(ty)
  }

  // Keep an independently typed lambda intact through a wrapper such
  // as Some((n: int) => n + 1). Treating every nested lambda as empty
  // can give a later value control over its already known result.
  pub(super) fn lambda_shape(&mut self, expr: &Expr, locals: Option<&Scope<'_>>) -> Option<Ty> {
    let ExprKind::Lambda(params, body) = &expr.value else {
      return None;
    };
    self.remaining = self.remaining.checked_sub(params.len())?;
    if !self.checking_receiver && matches!(**body, LambdaBody::Expression(_)) {
      return Some(Ty::function(vec![Ty::Never; params.len()], Ty::Never));
    }
    let mut types = Vec::with_capacity(params.len());
    let mut size = TypeSize::default();
    for (_, annotation) in params {
      let ty = match annotation {
        Some(a) => self.builder.ty(a).ok()?,
        None => Ty::Never,
      };
      size.include(&ty, expr.span).ok()?;
      types.push(ty);
    }
    // A local result annotation remains useful even if a later
    // argument will supply one or more of the parameter types.
    let result = if let LambdaBody::Block { result, .. } = body.as_ref() {
      self.declared_result(result)?
    } else if types.iter().any(incomplete) {
      Ty::Never
    } else {
      let args = types.iter().collect::<Vec<_>>();
      self
        .callback_value(expr, &args, locals)
        .unwrap_or(UNRESOLVED)
    };
    size.include(&result, expr.span).ok()?;
    Some(Ty::function(types, result))
  }

  pub(super) fn callback_result(
    &mut self,
    callback: &Expr,
    parameter: Option<&Ty>,
    scope: &Scope<'_>,
  ) -> Option<Ty> {
    self.callback_with_inputs(callback, parameter.as_slice(), scope)
  }

  pub(super) fn callback_with_inputs(
    &mut self,
    callback: &Expr,
    inputs: &[&Ty],
    scope: &Scope<'_>,
  ) -> Option<Ty> {
    self.callback_value(callback, inputs, Some(scope))
  }

  pub(super) fn callback_value(
    &mut self,
    callback: &Expr,
    inputs: &[&Ty],
    scope: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    use ExprKind as E;
    self.remaining = self.remaining.checked_sub(1)?;
    let result =
      |p: &mut Self, expr: &Expr, names: Option<&Scope<'_>>| p.callback_value(expr, inputs, names);
    match &callback.value {
      E::Lambda(params, body) => {
        if params.len() != inputs.len() {
          return None;
        }
        let body = match body.as_ref() {
          LambdaBody::Expression(expr) => expr,
          LambdaBody::Block { result, .. } => return self.declared_result(result),
        };
        let Some(scope) = scope else {
          return self.expr(body, None);
        };
        self.remaining = self.remaining.checked_sub(inputs.len())?;
        let mut locals = self.nested_scope(scope)?;
        for ((pattern, _), &ty) in params.iter().zip(inputs) {
          if let PatternKind::Bind(name, _) = &pattern.value {
            if name.value != "_" {
              locals.insert(name.local_key(), LocalType::borrowed(ty, false));
            }
          } else {
            locals.extend(self.visible_bindings(Some(ty.clone()), pattern, false)?);
          }
        }
        let result = self.expr(body, Some(&locals));
        if self.default_result == Some(&Ty::I32) && result.as_ref().is_none_or(hole) {
          return self.return_width(body, Some(&locals)).or(result);
        }
        result
      }
      E::Block(block) => self.block_result(block, scope, &result),
      E::Loop(head, block) => Some(self.loop_values(head, block, scope, result)?.0),
      E::If(cond, yes, Some(no)) => self.branches(cond, yes, no, scope, &result),
      E::Match(subject, arms) => self.match_result(subject, arms, scope, &result),
      _ => {
        let ty = if peers::reference(callback) {
          let ty = self.reference_expr(callback, scope, Some(inputs))?;
          self.charge(&ty)?;
          ty
        } else {
          self.expr(callback, scope)?
        };
        let Ty::Function(args, ret) = ty else {
          return None;
        };
        (args.len() == inputs.len() && *ret != Ty::Never).then_some(*ret)
      }
    }
  }

  pub(super) fn callback_parameter(&mut self, arg: &Expr, scope: &Scope<'_>) -> Option<Ty> {
    self.parameter_at(arg, scope, 1, 0)
  }

  // In reduce the accumulator, element and result have the same type.
  // Look for an annotation on either parameter before previewing the
  // callback value. A surrounding list or branch needs this evidence too.
  pub(in crate::check) fn reduce_item(&mut self, step: &Expr, scope: &Scope<'_>) -> Option<Ty> {
    self
      .parameter_annotation(step, 2, 0)
      .filter(usable_hint)
      .or_else(|| self.parameter_at(step, scope, 2, 1).filter(usable_hint))
  }

  pub(super) fn parameter_at(
    &mut self,
    arg: &Expr,
    scope: &Scope<'_>,
    arity: usize,
    index: usize,
  ) -> Option<Ty> {
    if let Some(ty) = self.parameter_annotation(arg, arity, index) {
      return Some(ty);
    }
    let Ty::Function(mut args, _) = self.expr(arg, Some(scope))? else {
      return None;
    };
    (args.len() == arity).then(|| args.swap_remove(index).into_parameter_value())
  }

  // An annotation is independent of local value bindings. Follow only
  // result expressions so that a lambda in a condition or statement never
  // determines the element type. Ordinary checking verifies every branch.
  pub(super) fn parameter_annotation(
    &mut self,
    expr: &Expr,
    arity: usize,
    index: usize,
  ) -> Option<Ty> {
    use ExprKind as E;
    self.remaining = self.remaining.checked_sub(1)?;
    match &expr.value {
      E::Lambda(params, _) if params.len() == arity => {
        self.builder.ty(params[index].1.as_ref()?).ok()
      }
      E::Block(block) => self.parameter_annotation(block.tail.as_deref()?, arity, index),
      E::Loop(head, block) => Some(
        self
          .loop_values(head, block, None, |p, expr, _| {
            p.parameter_annotation(expr, arity, index)
              .or(Some(Ty::Never))
          })?
          .0,
      ),
      E::If(_, yes, Some(no)) => yes
        .tail
        .as_deref()
        .and_then(|e| self.parameter_annotation(e, arity, index))
        .or_else(|| self.parameter_annotation(no, arity, index)),
      E::Match(_, arms) => {
        for arm in arms {
          if self.remaining == 0 {
            break;
          }
          if let Some(ty) = self.parameter_annotation(&arm.body, arity, index) {
            return Some(ty);
          }
        }
        None
      }
      _ => None,
    }
  }

  pub(super) fn projection(
    &mut self,
    name: &str,
    mut elem: Ty,
    arg: &Expr,
    locals: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    if incomplete(&elem)
      && let Some(ty) = self.callback_parameter(arg, locals?)
    {
      merge(&mut elem, ty)?;
    }
    Some(match name {
      "find_first" => Ty::option(elem),
      "filter" => Ty::list(elem),
      "map" => Ty::list(self.callback_result(arg, Some(&elem), locals?)?),
      "try_map" => {
        let result = self.callback_result(arg, Some(&elem), locals?)?;
        let out = result.outcome()?;
        out.with_success(Ty::list(out.success.clone()))
      }
      "filter_map" | "find_map" => {
        let result = self.callback_result(arg, Some(&elem), locals?)?;
        let outcome = result.outcome()?;
        if outcome.error.is_some() {
          return None;
        }
        if name == "find_map" {
          result
        } else {
          Ty::list(outcome.success.clone())
        }
      }
      _ => unreachable!(),
    })
  }
}

impl Builder<'_, '_> {
  // An annotation in a later branch can supply a missing parameter for
  // earlier callbacks. Share a single budget across the whole signature.
  pub(in crate::check) fn complete_callback_inputs(&self, arg: &Expr, inputs: &mut [Option<Ty>]) {
    if !matches!(
      arg.value,
      ExprKind::Block(_) | ExprKind::Loop(..) | ExprKind::If(..) | ExprKind::Match(..)
    ) {
      return;
    }
    let mut preview = Preview::new(self);
    let arity = inputs.len();
    for (index, slot) in inputs.iter_mut().enumerate() {
      if preview.remaining == 0 {
        break;
      }
      if slot.is_none()
        && let Some(ty) = preview.parameter_annotation(arg, arity, index)
        && preview.charge(&ty).is_some()
      {
        *slot = preview.valid(ty);
      }
    }
  }

  pub(in crate::check) fn reducer_input(&self, step: &Expr, index: usize) -> Option<Ty> {
    let mut preview = Preview::new(self);
    let ty = preview.parameter_at(step, &Scope::new(), 2, index)?;
    preview.valid(ty)
  }

  // A fold always preserves its accumulator type. If a lambda's return
  // expression reveals the wrapper, use the seed to fill its success type.
  pub(in crate::check) fn reducer_hint(&self, step: &Expr, seed: &Ty, elem: &Ty) -> Option<Ty> {
    if !matches!(
      step.value,
      ExprKind::Lambda(..)
        | ExprKind::Block(_)
        | ExprKind::Loop(..)
        | ExprKind::If(..)
        | ExprKind::Match(..)
    ) {
      return None;
    }
    let mut preview = Preview::new(self);
    let result = preview.callback_with_inputs(step, &[seed, elem], &Scope::new())?;
    let ty = result.outcome()?.with_success(seed.clone());
    preview.valid(ty)
  }

  pub(in crate::check) fn callback_input(&self, arg: &Expr) -> Option<Ty> {
    let mut preview = Preview::new(self);
    let ty = preview.callback_parameter(arg, &Scope::new())?;
    preview.valid(ty)
  }
}
