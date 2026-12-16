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
      "ok" => Ty::option(success.clone()),
      "err" => Ty::option(outcome.error?.clone()),
      _ => return None,
    })
  }
}

impl Builder<'_, '_> {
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
    let direct = match &receiver.value {
      ExprKind::Call(callee, _) => matches!(&callee.value,
        ExprKind::Variant(path, _) if path.args.is_empty()),
      _ => false,
    };
    if !incomplete(outcome.success) && (!direct || expected.is_none()) {
      return None;
    }
    let success = match expected {
      Some(ty) => ty.clone(),
      None => preview.recovery_type(outcome, arg?, name == "unwrap_or_else", &scope)?,
    };
    let ty = match outcome.error {
      Some(error) => Ty::result(success, error.clone()),
      None => Ty::option(success),
    };
    preview.valid(ty)
  }
}
