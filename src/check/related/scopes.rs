//! A record base, list operand or named argument can supply types to earlier expressions.
//! Follow local bindings along result paths within one preview budget.
//! All statements, patterns and guards are checked during ordinary lowering.

use super::*;

impl Preview<'_, '_, '_> {
  pub(super) fn extend_scope<'a>(
    &mut self,
    outer: &'a Scope<'_>,
    bindings: &'a [(&'a str, LocalType<'_>)],
  ) -> Option<Scope<'a>> {
    self.remaining = self.remaining.checked_sub(bindings.len())?;
    let mut visible = self.nested_scope(outer)?;
    visible.extend(bindings.iter().map(|(name, ty)| (*name, ty.view())));
    Some(visible)
  }

  pub(super) fn pattern_bindings<'a>(
    &mut self,
    subject: Ty,
    pattern: &'a Pattern,
    conditional: bool,
  ) -> Option<Bindings<'a>> {
    let subject = self.valid(subject)?;
    self.charge(&subject)?;
    let names = self.builder.pattern_types(&subject, pattern, conditional)?;
    for (_, local) in &names {
      self.charge(&local.ty)?;
    }
    Some(names)
  }

  pub(super) fn add_binding<'a>(
    &mut self,
    statement: &'a Stmt,
    visible: &mut Scope<'a>,
  ) -> Option<()> {
    use StmtKind as S;
    let (pattern, init, annotation, conditional) = match &statement.value {
      S::Let { pattern, ty, init } => (pattern, init, ty.as_ref(), false),
      S::LetElse(pattern, init, _) => (pattern, init, None, true),
      _ => return Some(()),
    };
    let subject = if let Some(ty) = annotation {
      self.builder.ty(ty).ok()?
    } else {
      self.scoped_expr(init, Some(visible))?
    };
    visible.extend(self.pattern_bindings(subject, pattern, conditional)?);
    Some(())
  }

  fn immutable_local<'a>(&'a self, name: &Ident, locals: &'a Scope<'_>) -> Option<&'a Ty> {
    if let Some(local) = locals.get(name.value.as_str()) {
      return (!local.mutable).then_some(&local.ty);
    }
    let outer = self.builder.vars.get(&name.value)?;
    (!outer.mutable).then_some(&outer.value.ty)
  }

  fn branch_bindings<'a>(
    &mut self,
    cond: &'a Condition,
    locals: Option<&Scope<'_>>,
  ) -> Option<(Bindings<'a>, Bindings<'a>)> {
    use ExprKind as E;
    let mut yes_names = Bindings::new();
    let mut no_names = Bindings::new();
    match cond {
      Condition::Let(pattern, init) => {
        let ty = self.scoped_expr(init, locals)?;
        yes_names = self.pattern_bindings(ty, pattern, true)?;
      }
      Condition::Bool(test) if let E::Is(base, ty) = &test.value => {
        if let E::Var(name) = &base.value
          && let Some(Ty::Union(types)) = self.immutable_local(name, locals?)
        {
          let member = self.builder.ty(ty).ok()?;
          let mut others = types.clone();
          others.remove(types.iter().position(|t| *t == member)?);
          yes_names.push((name.value.as_str(), LocalType::owned(member, false)));
          no_names.push((
            name.value.as_str(),
            LocalType::owned(Ty::union(others), false),
          ));
        }
      }
      _ => (),
    }
    Some((yes_names, no_names))
  }

  // Later tests see earlier successful bindings. A failed chain can
  // have stopped anywhere, so only a single test can narrow the else.
  pub(super) fn add_test<'a>(
    &mut self,
    test: &'a Condition,
    visible: &mut Option<Scope<'a>>,
  ) -> Bindings<'a> {
    let Some(names) = visible else {
      return Vec::new();
    };
    let Some((yes, no)) = self.branch_bindings(test, Some(names)) else {
      *visible = None;
      return Vec::new();
    };
    names.extend(yes);
    no
  }

  pub(in crate::check) fn guard_scope<'a>(
    &mut self,
    arm: &'a Arm,
    mut visible: Option<Scope<'a>>,
  ) -> Option<Scope<'a>> {
    if arm.has_guard_bindings() {
      for test in &arm.guard {
        self.add_test(test, &mut visible);
      }
    }
    visible
  }

  fn scoped_block(&mut self, block: &Block, locals: Option<&Scope<'_>>) -> Option<Ty> {
    let Some(tail) = block.tail.as_deref() else {
      return self.block(block, locals);
    };
    let Some(outer) = locals else {
      return self.scoped_expr(tail, None);
    };
    if block.stmts.is_empty() {
      return self.scoped_expr(tail, locals);
    }
    let mut visible = self.nested_scope(outer)?;
    for statement in &block.stmts {
      self.remaining = self.remaining.checked_sub(1)?;
      self.add_binding(statement, &mut visible)?;
    }
    self.scoped_expr(tail, Some(&visible))
  }

  pub(in crate::check) fn scoped_expr(
    &mut self,
    expr: &Expr,
    locals: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    use ExprKind as E;
    self.remaining = self.remaining.checked_sub(1)?;
    match &expr.value {
      E::Block(block) => self.scoped_block(block, locals),
      E::If(cond, yes, Some(no)) => {
        let mut visible = locals.and_then(|scope| self.nested_scope(scope));
        let mut no_names = Vec::new();
        for test in cond {
          let failed = self.add_test(test, &mut visible);
          if cond.len() == 1 {
            no_names = failed;
          }
        }
        Some(
          self
            .combine([true, false], |p, then| {
              if then {
                p.scoped_block(yes, visible.as_ref())
              } else {
                let other = locals.and_then(|outer| p.extend_scope(outer, &no_names));
                p.scoped_expr(no, other.as_ref())
              }
            })?
            .0,
        )
      }
      E::Match(subject, arms) => {
        let ty = self.scoped_expr(subject, locals)?;
        Some(
          self
            .combine(arms, |p, arm| {
              let names = p.pattern_bindings(ty.clone(), &arm.pattern, true)?;
              let visible = locals.and_then(|outer| p.extend_scope(outer, &names));
              let visible = p.guard_scope(arm, visible);
              p.scoped_expr(&arm.body, visible.as_ref())
            })?
            .0,
        )
      }
      _ => self.expr(expr, locals),
    }
  }
}
