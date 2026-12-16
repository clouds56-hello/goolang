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
    if let ExprKind::Lambda(params, body) = &callback.value {
      self.remaining = self.remaining.checked_sub(scope.len())?;
      let mut locals = scope.clone();
      match (params.as_slice(), parameter) {
        ([], None) => {}
        ([(name, _)], Some(ty)) => {
          locals.insert(&name.value, ty);
        }
        _ => return None,
      }
      return self.expr(body, Some(&locals));
    }
    if let Ty::Function(_, ret) = self.expr(callback, Some(scope))? {
      return Some(*ret);
    }
    None
  }

  pub(super) fn callback_parameter(&mut self, arg: &Expr, scope: &Scope<'_>) -> Option<Ty> {
    if let ExprKind::Lambda(params, _) = &arg.value {
      let [(_, Some(annotation))] = params.as_slice() else {
        return None;
      };
      return self.builder.ty(annotation).ok();
    }
    let Ty::Function(mut args, _) = self.expr(arg, Some(scope))? else {
      return None;
    };
    if args.len() == 1 { args.pop() } else { None }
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
  pub(in crate::check) fn callback_input(&self, arg: &Expr) -> Option<Ty> {
    let mut preview = Preview::new(self);
    let ty = preview.callback_parameter(arg, &Scope::new())?;
    preview.valid(ty)
  }
}
