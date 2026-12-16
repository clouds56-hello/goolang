//! Look for related break values on ordinary block, if and match paths.
//! Follow local scopes without lowering or executing a second copy of
//! the body. A nested loop or lambda introduces its own exit boundary.

use super::*;

impl Preview<'_, '_, '_> {
  pub(in crate::check) fn loop_context(&mut self, block: &Block) -> Option<Ty> {
    let (ty, needed) = self.loop_values(block, Some(&Scope::new()), Self::scoped_expr)?;
    if needed { self.valid(ty) } else { None }
  }

  pub(super) fn loop_values(
    &mut self,
    block: &Block,
    locals: Option<&Scope<'_>>,
    mut project: impl FnMut(&mut Self, &Expr, Option<&Scope<'_>>) -> Option<Ty>,
  ) -> Option<(Ty, bool)> {
    let mut values = Vec::new();
    self.exit_block(block, locals, &mut |p, expr, scope| {
      let ty = match expr {
        Some(expr) => project(p, expr, scope),
        None => Some(Ty::Unit),
      };
      let more = ty.as_ref().is_none_or(incomplete);
      values.push(ty);
      more
    })?;
    self.combine(values, |_, ty| ty)
  }

  pub(in crate::check) fn exit_block(
    &mut self,
    block: &Block,
    locals: Option<&Scope<'_>>,
    visit: &mut impl FnMut(&mut Self, Option<&Expr>, Option<&Scope<'_>>) -> bool,
  ) -> Option<bool> {
    use StmtKind as S;
    let mut visible = locals.and_then(|outer| self.nested_scope(outer));
    for statement in &block.stmts {
      self.remaining = self.remaining.checked_sub(1)?;
      let scope = visible.as_ref();
      let more = match &statement.value {
        S::Break(Some(value)) => {
          self.exit_expr(value, scope, visit)? && visit(self, Some(value), scope)
        }
        S::Break(None) => visit(self, None, scope),
        S::Eval(e) | S::Return(Some(e)) | S::Assign(_, _, e) | S::Let { init: e, .. } => {
          self.exit_expr(e, scope, visit)?
        }
        S::LetElse(_, init, otherwise) => {
          self.exit_expr(init, scope, visit)? && self.exit_block(otherwise, scope, visit)?
        }
        _ => true,
      };
      if !more {
        return Some(false);
      }
      if let Some(names) = &mut visible
        && self.add_binding(statement, names).is_none()
      {
        // Continue to use literals even when local names are uncertain.
        visible = None;
      }
    }
    match &block.tail {
      Some(e) => self.exit_expr(e, visible.as_ref(), visit),
      None => Some(true),
    }
  }

  fn exit_expr(
    &mut self,
    expr: &Expr,
    locals: Option<&Scope<'_>>,
    visit: &mut impl FnMut(&mut Self, Option<&Expr>, Option<&Scope<'_>>) -> bool,
  ) -> Option<bool> {
    use ExprKind as E;
    self.remaining = self.remaining.checked_sub(1)?;
    match &expr.value {
      E::Block(body) => self.exit_block(body, locals, visit),
      E::If(test, yes, no) => {
        let (Condition::Bool(input) | Condition::Let(_, input)) = test;
        if !self.exit_expr(input, locals, visit)? {
          return Some(false);
        }
        let bindings = self.branch_bindings(test, locals);
        let names = bindings
          .as_ref()
          .and_then(|(yes, _)| self.extend_scope(locals?, yes));
        if !self.exit_block(yes, names.as_ref(), visit)? {
          return Some(false);
        }
        if let Some(e) = no {
          let names = bindings
            .as_ref()
            .and_then(|(_, no)| self.extend_scope(locals?, no));
          return self.exit_expr(e, names.as_ref(), visit);
        }
        Some(true)
      }
      E::Match(subject, arms) => {
        if !self.exit_expr(subject, locals, visit)? {
          return Some(false);
        }
        let ty = self.scoped_expr(subject, locals);
        for arm in arms {
          self.remaining = self.remaining.checked_sub(1)?;
          let bindings = ty
            .as_ref()
            .and_then(|ty| self.pattern_bindings(ty.clone(), &arm.pattern, true));
          let names = bindings
            .as_ref()
            .and_then(|names| self.extend_scope(locals?, names));
          if let Some(guard) = &arm.guard
            && !self.exit_expr(guard, names.as_ref(), visit)?
          {
            return Some(false);
          }
          if !self.exit_expr(&arm.body, names.as_ref(), visit)? {
            return Some(false);
          }
        }
        Some(true)
      }
      _ => Some(true),
    }
  }
}
