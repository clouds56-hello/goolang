//! A record base, list operand or named argument can supply types to earlier expressions.
//! Follow local bindings along result paths within one preview budget.
//! All statements, patterns and guards are checked during ordinary lowering.

use super::*;

// A result path can describe a value or the return type of a callback.
// Both projections must observe exactly the same local bindings.
type Project<'a, P> = &'a dyn Fn(&mut P, &Expr, Option<&Scope<'_>>) -> Option<Ty>;

impl Preview<'_, '_, '_> {
  // Install the entry value and report whether a manager can
  // suppress a failure. An open result gets the same hint as in with_block.
  pub(super) fn add_context<'a>(
    &mut self,
    manager: &Expr,
    binding: Option<&'a Ident>,
    visible: &mut Scope<'a>,
  ) -> Option<bool> {
    let ty = self.receiver_in(manager, Some(visible))?;
    let python =
      ty.is_python() || ty == Ty::Never && self.builder.env.scopes.python_imports.is_some();
    let exit = manager.protocol_span(manager.span).at("exit".to_owned());
    let can_suppress = python
      || self
        .builder
        .exit_status(&ty, &exit, self.variable(&exit, visible).as_ref())
        .ok()?
        .is_some();
    if let Some(name) = binding.filter(|id| id.value != "_") {
      let entered = if python {
        Ty::PyObject
      } else {
        self.protocol_result(
          manager,
          ty,
          manager.protocol_span(name.span),
          "enter",
          visible,
        )?
      };
      visible.insert(name.local_key(), LocalType::owned(entered, false));
    }
    Some(can_suppress)
  }

  // A missing type also previews as Never. Look for an actual transfer
  // before narrowing a union. A status hook can suppress a failure.
  fn exits(
    &mut self,
    block: &Block,
    locals: Option<&Scope<'_>>,
    bindings: &[(Cow<'_, str>, LocalType<'_>)],
  ) -> Option<bool> {
    use StmtKind as S;
    let Some((last, prior)) = block.stmts.split_last() else {
      return Some(false);
    };
    if block.tail.is_some() {
      return Some(false);
    }
    match &last.value {
      S::Return(_) | S::Break(..) | S::Continue(_) => Some(true),
      S::With(manager, binding, body) => {
        self.remaining = self.remaining.checked_sub(1)?;
        let empty = Scope::new();
        let mut visible = self.extend_scope(locals.unwrap_or(&empty), bindings)?;
        for statement in prior {
          self.remaining = self.remaining.checked_sub(1)?;
          self.add_binding(statement, &mut visible)?;
        }
        if self.add_context(manager, binding.as_ref(), &mut visible)? {
          return Some(false);
        }
        self.exits(body, Some(&visible), &[])
      }
      _ => Some(false),
    }
  }

  pub(super) fn extend_scope<'a>(
    &mut self,
    outer: &'a Scope<'_>,
    bindings: &'a [(Cow<'a, str>, LocalType<'_>)],
  ) -> Option<Scope<'a>> {
    self.remaining = self.remaining.checked_sub(bindings.len())?;
    let mut visible = self.nested_scope(outer)?;
    visible.extend(
      bindings
        .iter()
        .map(|(name, ty)| (Cow::Borrowed(name.as_ref()), ty.view())),
    );
    Some(visible)
  }

  pub(super) fn pattern_bindings<'a>(
    &mut self,
    subject: Ty,
    pattern: &'a Pattern,
    conditional: bool,
  ) -> Option<Bindings<'a>> {
    // While ruling out a receiver, a binding can carry an opaque
    // component through a tuple or a constructor pattern. Ordinary
    // argument hints still require a complete subject.
    if self.tracking_owners() && !missing(&subject) {
      TypeSize::default().include(&subject, pattern.span).ok()?;
      subject.validate(false, pattern.span).ok()?;
    } else if !usable_hint(&subject) {
      return None;
    }
    self.charge(&subject)?;
    let names = self.builder.pattern_types(&subject, pattern, conditional)?;
    for (_, local) in &names {
      self.charge(&local.ty)?;
    }
    Some(names)
  }

  // When an overload obscures the type of a binding, retain its name.
  // A subsequent lookup must not see a shadowed outer declaration.
  pub(super) fn visible_bindings<'a>(
    &mut self,
    subject: Option<Ty>,
    pattern: &'a Pattern,
    conditional: bool,
  ) -> Option<Bindings<'a>> {
    if let Some(ty) = subject
      && let Some(names) = self.pattern_bindings(ty, pattern, conditional)
    {
      return Some(names);
    }
    if !self.checking_receiver && !self.looking_for_column {
      return None;
    }
    let mut names = Vec::new();
    self.shadow(pattern, &mut names)?;
    Some(names)
  }

  fn shadow<'a>(&mut self, pattern: &'a Pattern, names: &mut Bindings<'a>) -> Option<()> {
    use PatternKind as P;
    self.remaining = self.remaining.checked_sub(1)?;
    let mut bind = |name: &'a Ident, mutable| {
      if name.value != "_" {
        names.push((name.local_key(), LocalType::owned(UNRESOLVED, mutable)));
      }
    };
    match &pattern.value {
      P::Bind(name, mutable) => bind(name, *mutable),
      P::At(name, mutable, inner) => {
        bind(name, *mutable);
        self.shadow(inner, names)?;
      }
      P::Tuple(items) | P::Variant(_, _, items) => {
        for item in items {
          self.shadow(item, names)?;
        }
      }
      P::Struct { fields, .. } => {
        for (_, item) in fields {
          self.shadow(item, names)?;
        }
      }
      P::List(parts) | P::TupleRest(parts) => {
        if let Some((name, mutable)) = parts.rest.as_ref().and_then(|r| r.binding.as_ref()) {
          bind(name, *mutable);
        }
        for item in parts.prefix.iter().chain(&parts.suffix) {
          self.shadow(item, names)?;
        }
      }
      P::Typed(inner, _) => self.shadow(inner, names)?,
      // Every alternative must bind the same names.
      P::Or(options) => self.shadow(options.first()?, names)?,
      P::Range(..) | P::Int(_) | P::Literal(_) | P::Bool(_) | P::Str(_) => {}
    }
    Some(())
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
      S::Eval(expr) => {
        self.after_guard(expr, visible)?;
        return Some(());
      }
      _ => return Some(()),
    };
    let subject = if let Some(ty) = annotation {
      self.builder.ty(ty).ok()
    } else {
      self.expr(init, Some(visible))
    };
    visible.extend(self.visible_bindings(subject, pattern, conditional)?);
    Some(())
  }

  // Follow just the operands that can affect the next argument.
  // A short-circuit right side runs with its own bindings.
  pub(in crate::check) fn after_argument<'a>(
    &mut self,
    expr: &'a Expr,
    visible: &mut Scope<'a>,
  ) -> Option<()> {
    self.remaining = self.remaining.checked_sub(1)?;
    match &expr.value {
      ExprKind::If(..) => self.after_guard(expr, visible),
      ExprKind::Binary(Binary::And | Binary::Or, left, _) => self.after_argument(left, visible),
      _ => expr
        .value
        .visit_operands(|inner| self.after_argument(inner, visible).is_some())
        .then_some(()),
    }
  }

  fn after_guard<'a>(&mut self, expr: &'a Expr, visible: &mut Scope<'a>) -> Option<()> {
    if let ExprKind::If(tests, yes, no) = &expr.value
      && let [test @ Condition::Bool(cond)] = tests.as_ref()
      && matches!(
        cond.value,
        ExprKind::Is(..)
          | ExprKind::Unary(Unary::Not, _)
          | ExprKind::Binary(Binary::And | Binary::Or, ..)
      )
    {
      let (when_true, when_false) = self.branch_bindings(test, Some(visible))?;
      let left = self.exits(yes, Some(visible), &when_true)?;
      let right = match no.as_deref().map(|e| &e.value) {
        Some(ExprKind::Block(b)) => self.exits(b, Some(visible), &when_false)?,
        _ => false,
      };
      if left != right {
        visible.extend(if left { when_false } else { when_true });
      }
    }
    Some(())
  }

  fn immutable_local<'a>(&'a self, name: &Ident, locals: &'a Scope<'_>) -> Option<&'a Ty> {
    if let Some(local) = locals.get(name.local_key().as_ref()) {
      return (!local.mutable).then_some(&local.ty);
    }
    let outer = self.builder.vars.get(name.local_key().as_ref())?;
    (!outer.mutable).then_some(&outer.value.ty)
  }

  fn branch_bindings<'a>(
    &mut self,
    cond: &'a Condition,
    locals: Option<&Scope<'_>>,
  ) -> Option<(Bindings<'a>, Bindings<'a>)> {
    match cond {
      Condition::Let(pattern, init) => {
        let ty = self.expr(init, locals);
        Some((self.visible_bindings(ty, pattern, true)?, vec![]))
      }
      Condition::Bool(test) => self.boolean_bindings(test, locals),
    }
  }

  // Follow the same paths as Builder::boolean. A repeated test on
  // an already excluded or known member adds no further evidence.
  pub(super) fn boolean_bindings<'a>(
    &mut self,
    test: &'a Expr,
    locals: Option<&Scope<'_>>,
  ) -> Option<(Bindings<'a>, Bindings<'a>)> {
    use ExprKind as E;
    self.remaining = self.remaining.checked_sub(1)?;
    match &test.value {
      E::Unary(Unary::Not, inner) => {
        let (yes, no) = self.boolean_bindings(inner, locals)?;
        Some((no, yes))
      }
      E::Binary(op @ (Binary::And | Binary::Or), left, right) => {
        let (yes, no) = self.boolean_bindings(left, locals)?;
        let and = *op == Binary::And;
        let mut known = if and { yes } else { no };
        let scope = self.extend_scope(locals?, &known)?;
        let (yes, no) = self.boolean_bindings(right, Some(&scope))?;
        if and {
          known.extend(yes);
          Some((known, vec![]))
        } else {
          known.extend(no);
          Some((vec![], known))
        }
      }
      E::Is(base, IsTarget::TypeOrName(ty), negated)
        if let E::Var(name) = &base.value
          && let Some(Ty::Union(types)) = self.immutable_local(name, locals?) =>
      {
        let member = self.builder.ty(ty).ok()?;
        let Some(index) = types.iter().position(|t| *t == member) else {
          return Some((vec![], vec![]));
        };
        let mut others = types.clone();
        others.remove(index);
        self.charge(&member)?;
        let others = Ty::union(others);
        self.charge(&others)?;
        let selected = vec![(name.local_key(), LocalType::owned(member, false))];
        let rest = vec![(name.local_key(), LocalType::owned(others, false))];
        Some(if *negated {
          (rest, selected)
        } else {
          (selected, rest)
        })
      }
      _ => Some((vec![], vec![])),
    }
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

  pub(in crate::check) fn block(
    &mut self,
    block: &Block,
    locals: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    self.block_result(block, locals, &Self::expr)
  }

  pub(super) fn block_result(
    &mut self,
    block: &Block,
    locals: Option<&Scope<'_>>,
    project: Project<'_, Self>,
  ) -> Option<Ty> {
    if block.stmts.is_empty() && block.tail.is_none() {
      return Some(Ty::dict(Ty::Never, Ty::Never));
    }
    if self.exits(block, locals, &[])? {
      return Some(Ty::Never);
    }
    let tail = block.tail.as_deref()?;
    let Some(outer) = locals else {
      return project(self, tail, None);
    };
    if block.stmts.is_empty() {
      return project(self, tail, locals);
    }
    let mut visible = self.nested_scope(outer)?;
    for statement in &block.stmts {
      self.remaining = self.remaining.checked_sub(1)?;
      self.add_binding(statement, &mut visible)?;
    }
    project(self, tail, Some(&visible))
  }

  pub(super) fn branches(
    &mut self,
    cond: &[Condition],
    yes: &Block,
    no: &Expr,
    locals: Option<&Scope<'_>>,
    project: Project<'_, Self>,
  ) -> Option<Ty> {
    let mut visible = locals.and_then(|scope| self.nested_scope(scope));
    let mut no_names = Vec::new();
    for test in cond {
      let failed = self.add_test(test, &mut visible);
      if cond.len() == 1 {
        no_names = failed;
      }
    }
    self
      .combine([true, false], |p, then| {
        if then {
          p.block_result(yes, visible.as_ref(), project)
        } else {
          let other = locals.and_then(|outer| p.extend_scope(outer, &no_names));
          project(p, no, other.as_ref())
        }
      })
      .map(|(ty, _)| ty)
  }

  pub(super) fn match_result(
    &mut self,
    subject: &Expr,
    arms: &[Arm],
    locals: Option<&Scope<'_>>,
    project: Project<'_, Self>,
  ) -> Option<Ty> {
    let ty = self.expr(subject, locals);
    self
      .combine(arms, |p, arm| {
        let names = p.visible_bindings(ty.clone(), &arm.pattern, true)?;
        let visible = locals.and_then(|outer| p.extend_scope(outer, &names));
        let visible = p.guard_scope(arm, visible);
        project(p, &arm.body, visible.as_ref())
      })
      .map(|(ty, _)| ty)
  }
}
