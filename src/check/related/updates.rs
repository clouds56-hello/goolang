//! A record's base can supply types to fields written before it. Follow
//! local bindings along its result paths, within the same preview budget.
//! All statements, patterns and guards are checked during ordinary lowering.

use super::*;

type Bindings<'a> = Vec<(&'a str, Ty)>;

impl Preview<'_, '_, '_> {
  fn update_scope<'a>(
    &mut self,
    outer: &'a Scope<'_>,
    bindings: &'a [(&'a str, Ty)],
  ) -> Option<Scope<'a>> {
    self.remaining = self.remaining.checked_sub(bindings.len())?;
    let mut visible = self.nested_scope(outer)?;
    visible.extend(bindings.iter().map(|(name, ty)| (*name, Cow::Borrowed(ty))));
    Some(visible)
  }

  fn update_bindings<'a>(
    &mut self,
    subject: Ty,
    pattern: &'a Pattern,
    conditional: bool,
  ) -> Option<Bindings<'a>> {
    let subject = self.valid(subject)?;
    self.charge(&subject)?;
    let names = self.builder.pattern_types(&subject, pattern, conditional)?;
    for (_, ty) in &names {
      self.charge(ty)?;
    }
    Some(names)
  }

  fn update_block(&mut self, block: &Block, locals: Option<&Scope<'_>>) -> Option<Ty> {
    use StmtKind as S;
    let Some(tail) = block.tail.as_deref() else {
      return self.block(block, locals);
    };
    let Some(outer) = locals else {
      return self.update_source(tail, None);
    };
    if block.stmts.is_empty() {
      return self.update_source(tail, locals);
    }
    let mut visible = self.nested_scope(outer)?;
    for statement in &block.stmts {
      self.remaining = self.remaining.checked_sub(1)?;
      let (pattern, init, annotation, conditional) = match &statement.value {
        S::Let { pattern, ty, init } => (pattern, init, ty.as_ref(), false),
        S::LetElse(pattern, init, _) => (pattern, init, None, true),
        _ => continue,
      };
      let subject = if let Some(ty) = annotation {
        self.builder.ty(ty).ok()?
      } else {
        self.update_source(init, Some(&visible))?
      };
      for (name, ty) in self.update_bindings(subject, pattern, conditional)? {
        visible.insert(name, Cow::Owned(ty));
      }
    }
    self.update_source(tail, Some(&visible))
  }

  pub(super) fn update_source(&mut self, expr: &Expr, locals: Option<&Scope<'_>>) -> Option<Ty> {
    use ExprKind as E;
    self.remaining = self.remaining.checked_sub(1)?;
    match &expr.value {
      E::Block(block) => self.update_block(block, locals),
      E::If(cond, yes, Some(no)) => {
        let mut yes_names = Bindings::new();
        let mut no_names = Bindings::new();
        match cond {
          Condition::Let(pattern, init) => {
            let ty = self.update_source(init, locals)?;
            yes_names = self.update_bindings(ty, pattern, true)?;
          }
          Condition::Bool(test) if let E::Is(base, ty) = &test.value => {
            if let E::Var(name) = &base.value
              && !locals?.contains_key(name.value.as_str())
              && let Some(binding) = self.builder.vars.get(&name.value)
              && !binding.mutable
              && let Ty::Union(types) = &binding.value.ty
            {
              let member = self.builder.ty(ty).ok()?;
              let mut others = types.clone();
              others.remove(types.iter().position(|t| *t == member)?);
              yes_names.push((name.value.as_str(), member));
              no_names.push((name.value.as_str(), Ty::union(others)));
            }
          }
          _ => (),
        }
        Some(
          self
            .combine([true, false], |p, then| {
              let names = if then { &yes_names } else { &no_names };
              let visible = locals.and_then(|outer| p.update_scope(outer, names));
              if then {
                p.update_block(yes, visible.as_ref())
              } else {
                p.update_source(no, visible.as_ref())
              }
            })?
            .0,
        )
      }
      E::Match(subject, arms) => {
        let ty = self.update_source(subject, locals)?;
        Some(
          self
            .combine(arms, |p, arm| {
              let names = p.update_bindings(ty.clone(), &arm.pattern, true)?;
              let visible = locals.and_then(|outer| p.update_scope(outer, &names));
              p.update_source(&arm.body, visible.as_ref())
            })?
            .0,
        )
      }
      _ => self.expr(expr, locals),
    }
  }
}
