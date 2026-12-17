//! A callback can supply the input type of an empty list and the result
//! type of a related lookup. Keep analysis in the current preview budget.

use super::*;

impl Preview<'_, '_, '_> {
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

  fn callback_block(
    &mut self,
    block: &Block,
    inputs: &[&Ty],
    scope: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    let Some(tail) = &block.tail else {
      return self.block(block, scope).filter(|ty| *ty == Ty::Never);
    };
    let visible = if block.stmts.is_empty() { scope } else { None };
    self.callback_value(tail, inputs, visible)
  }

  fn callback_value(
    &mut self,
    callback: &Expr,
    inputs: &[&Ty],
    scope: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    use ExprKind as E;
    self.remaining = self.remaining.checked_sub(1)?;
    match &callback.value {
      E::Lambda(params, body) => {
        if params.len() != inputs.len() {
          return None;
        }
        let Some(scope) = scope else {
          return self.expr(body, None);
        };
        self.remaining = self.remaining.checked_sub(inputs.len())?;
        let mut locals = self.nested_scope(scope)?;
        for ((pattern, _), &ty) in params.iter().zip(inputs) {
          if let PatternKind::Bind(name, _) = &pattern.value {
            if name.value != "_" {
              locals.insert(&name.value, Cow::Borrowed(ty));
            }
          } else {
            for (name, part) in self.pattern_bindings(ty.clone(), pattern, false)? {
              locals.insert(name, Cow::Owned(part));
            }
          }
        }
        self.expr(body, Some(&locals))
      }
      E::Block(block) => self.callback_block(block, inputs, scope),
      E::Loop(head, block) => Some(
        self
          .loop_values(head, block, scope, |p, expr, names| {
            p.callback_value(expr, inputs, names)
          })?
          .0,
      ),
      E::If(cond, yes, Some(no)) => {
        let visible = match cond.as_ref() {
          [Condition::Bool(e)] if !matches!(e.value, E::Is(..)) => scope,
          _ => None,
        };
        Some(
          self
            .combine([true, false], |p, then| {
              if then {
                p.callback_block(yes, inputs, visible)
              } else {
                p.callback_value(no, inputs, visible)
              }
            })?
            .0,
        )
      }
      E::Match(_, arms) => Some(
        self
          .combine(arms, |p, arm| p.callback_value(&arm.body, inputs, None))?
          .0,
      ),
      _ => {
        let Ty::Function(args, ret) = self.expr(callback, scope)? else {
          return None;
        };
        (args.len() == inputs.len()).then_some(*ret)
      }
    }
  }

  pub(super) fn callback_parameter(&mut self, arg: &Expr, scope: &Scope<'_>) -> Option<Ty> {
    self.parameter_at(arg, scope, 1, 0)
  }

  fn parameter_at(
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
    (args.len() == arity).then(|| args.swap_remove(index))
  }

  // An annotation is independent of local value bindings. Follow only
  // result expressions so that a lambda in a condition or statement never
  // determines the element type. Ordinary checking verifies every branch.
  fn parameter_annotation(&mut self, expr: &Expr, arity: usize, index: usize) -> Option<Ty> {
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
