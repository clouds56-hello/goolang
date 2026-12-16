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
    if let ExprKind::Lambda(params, body) = &callback.value {
      if params.len() != inputs.len() {
        return None;
      }
      self.remaining = self.remaining.checked_sub(scope.len() + inputs.len())?;
      let mut locals = scope.clone();
      for ((name, _), &ty) in params.iter().zip(inputs) {
        if name.value != "_" {
          locals.insert(&name.value, ty);
        }
      }
      return self.expr(body, Some(&locals));
    }
    if let Ty::Function(args, ret) = self.expr(callback, Some(scope))?
      && args.len() == inputs.len()
    {
      return Some(*ret);
    }
    None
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
    if let ExprKind::Lambda(params, _) = &arg.value {
      if params.len() != arity {
        return None;
      }
      return self.builder.ty(params[index].1.as_ref()?).ok();
    }
    let Ty::Function(mut args, _) = self.expr(arg, Some(scope))? else {
      return None;
    };
    (args.len() == arity).then(|| args.swap_remove(index))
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
  pub(in crate::check) fn reducer_input(&self, step: &Expr, index: usize) -> Option<Ty> {
    let mut preview = Preview::new(self);
    let ty = preview.parameter_at(step, &Scope::new(), 2, index)?;
    preview.valid(ty)
  }

  // A fold always preserves its accumulator type. If a lambda's return
  // expression reveals the wrapper, use the seed to fill its success type.
  pub(in crate::check) fn reducer_hint(&self, step: &Expr, seed: &Ty, elem: &Ty) -> Option<Ty> {
    if !matches!(step.value, ExprKind::Lambda(..)) {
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
