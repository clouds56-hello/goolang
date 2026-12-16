//! Discover result types without invoking callbacks or lowering a second
//! copy of the receiver. All nested lookups share the same preview budget.

use super::*;
use crate::types::Outcome;

impl Preview<'_, '_, '_> {
  fn callback_result(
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

  fn callback_parameter(&mut self, arg: &Expr, scope: &Scope<'_>) -> Option<Ty> {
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

  fn recovery_type(
    &mut self,
    outcome: Outcome<'_>,
    arg: &Expr,
    lazy: bool,
    scope: &Scope<'_>,
  ) -> Option<Ty> {
    let mut success = outcome.success.clone();
    if incomplete(&success) {
      let value = if lazy {
        self.callback_result(arg, outcome.error, scope)?
      } else {
        self.expr(arg, Some(scope))?
      };
      merge(&mut success, value)?;
    }
    Some(success)
  }

  pub(super) fn outcome_result(
    &mut self,
    name: &Ident,
    first: &Expr,
    args: &[Expr],
    locals: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    let input = self.expr(first, locals)?;
    let outcome = input.outcome()?;
    let success = outcome.success;
    Some(match name.value.as_str() {
      "is_some" | "is_none" | "is_ok" | "is_err" => Ty::Bool,
      "unwrap_or" | "unwrap_or_else" => self.recovery_type(
        outcome,
        args.first()?,
        name.value == "unwrap_or_else",
        locals?,
      )?,
      "ok_or" => Ty::result(success.clone(), self.expr(args.first()?, locals)?),
      "ok_or_else" => Ty::result(
        success.clone(),
        self.callback_result(args.first()?, None, locals?)?,
      ),
      "filter" => input,
      "map" => outcome.with_success(self.callback_result(args.first()?, Some(success), locals?)?),
      "map_err" => Ty::result(
        success.clone(),
        self.callback_result(args.first()?, outcome.error, locals?)?,
      ),
      "and_then" | "or_else" => {
        let on_error = name.value == "or_else";
        let param = if on_error {
          outcome.error
        } else {
          Some(success)
        };
        let mut result = self.callback_result(args.first()?, param, locals?)?;
        if incomplete(&result) {
          merge(&mut result, chain_template(outcome, on_error))?;
        }
        result
      }
      "ok" => Ty::option(success.clone()),
      "err" => Ty::option(outcome.error?.clone()),
      _ => return None,
    })
  }
}

// and_then keeps its input's error. or_else keeps its input's success.
// Only the component produced by the callback remains unknown.
fn chain_template(input: Outcome<'_>, on_error: bool) -> Ty {
  if on_error {
    match input.error {
      Some(_) => Ty::result(input.success.clone(), Ty::Never),
      None => Ty::option(input.success.clone()),
    }
  } else {
    input.with_success(Ty::Never)
  }
}

impl Builder<'_, '_> {
  pub(in crate::check) fn chain_hint(
    &self,
    callback: &Expr,
    input: Outcome<'_>,
    on_error: bool,
  ) -> Option<Ty> {
    input.error?;
    let param = if on_error {
      input.error
    } else {
      Some(input.success)
    };
    let mut preview = Preview::new(self);
    let mut ty = preview.callback_result(callback, param, &Scope::new())?;
    if !incomplete(&ty) {
      return None;
    }
    merge(&mut ty, chain_template(input, on_error))?;
    preview.valid(ty)
  }

  // A missing constructor can get its success type from an expected
  // output or from the fallback. No expression is lowered by this pass.
  pub(in crate::check) fn outcome_hint(
    &self,
    name: &str,
    receiver: &Expr,
    arg: Option<&Expr>,
    expected: Option<&Ty>,
  ) -> Option<Ty> {
    let expected = match name {
      "map" | "filter" | "map_err" | "and_then" | "or_else" => {
        return self.transform_hint(name, receiver, arg?, expected);
      }
      "ok_or" | "ok_or_else" => Some(context::unique(expected, |ty| {
        let out = ty.outcome()?;
        out.error.map(|_| out.success)
      })?),
      "unwrap_or" | "unwrap_or_else" => expected,
      _ => return None,
    };
    let mut preview = Preview::new(self);
    let scope = Scope::new();
    let input = preview.expr(receiver, Some(&scope))?;
    let outcome = input.outcome()?;
    // Direct calls can carry literal context through lookups, conversions
    // and chains. Never coerce an existing option to a different wrapper.
    if !incomplete(outcome.success)
      && (expected.is_none_or(|ty| ty == outcome.success)
        || !matches!(
          receiver.value,
          ExprKind::Call(..) | ExprKind::Binary(Binary::Pipe, ..)
        ))
    {
      return None;
    }
    let success = match expected {
      Some(ty) => ty.clone(),
      None => preview.recovery_type(outcome, arg?, name == "unwrap_or_else", &scope)?,
    };
    preview.valid(outcome.with_success(success))
  }

  fn transform_hint(
    &self,
    name: &str,
    receiver: &Expr,
    callback: &Expr,
    expected: Option<&Ty>,
  ) -> Option<Ty> {
    let mut preview = Preview::new(self);
    let scope = Scope::new();
    let input = preview.expr(receiver, Some(&scope))?;
    let outcome = input.outcome()?;
    if !incomplete(&input) && expected.is_none() {
      return None;
    }
    let target = context::unique(expected, |ty| {
      let out = ty.outcome()?;
      (out.error.is_some() == outcome.error.is_some()).then_some(out)
    });
    let mut success = outcome.success.clone();
    let mut error = outcome.error.cloned();
    let on_error = matches!(name, "or_else" | "map_err");
    if let Some(target) = target {
      if on_error || name == "filter" {
        success = target.success.clone();
      } else {
        error = target.error.cloned();
      }
    }
    // A typed callback can tell us what an absent payload would have been.
    if let Some(param) = if on_error {
      error.as_mut()
    } else {
      Some(&mut success)
    } && incomplete(param)
    {
      merge(param, preview.callback_parameter(callback, &scope)?)?;
    }
    if name == "or_else" && incomplete(&success) {
      let result = preview.callback_result(callback, error.as_ref(), &scope)?;
      merge(&mut success, result.outcome()?.success.clone())?;
    }
    if name == "and_then"
      && let Some(e) = &mut error
      && incomplete(e)
    {
      let result = preview.callback_result(callback, Some(&success), &scope)?;
      merge(e, result.outcome()?.error?.clone())?;
    }
    let ty = match error {
      Some(e) => Ty::result(success, e),
      None => Ty::option(success),
    };
    if ty == input {
      return None;
    }
    preview.valid(ty)
  }
}
