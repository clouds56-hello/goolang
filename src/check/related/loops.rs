//! Preview values in their lexical scopes. Inner loops can send
//! results to a named outer loop or use an outer dictionary.
//! A shadowed name never supplies evidence for that outer binding.

use super::*;

// The visitor stops once it has enough evidence to check the result.
type Visit<'v, P> = &'v mut dyn FnMut(&mut P, Option<&Expr>, Option<&Scope<'_>>) -> bool;

#[derive(Clone, Copy)]
enum SearchTarget<'a> {
  Break {
    label: Option<&'a Ident>,
    local: bool,
  },
  Return,
  DictionaryColumn(&'a Ident, Column),
}

impl SearchTarget<'_> {
  fn accepts(self, name: Option<&Ident>) -> bool {
    let Self::Break { label, local } = self else {
      return false;
    };
    match name {
      Some(name) => label.is_some_and(|id| id.local_key() == name.local_key()),
      None => local,
    }
  }

  fn nested(self, name: Option<&Ident>) -> Option<Self> {
    let Self::Break { label, .. } = self else {
      return Some(self);
    };
    let label = label?;
    if name.is_some_and(|inner| inner.local_key() == label.local_key()) {
      return None;
    }
    Some(Self::Break {
      label: Some(label),
      local: false,
    })
  }
}

impl Preview<'_, '_, '_> {
  pub(in crate::check) fn loop_context(&mut self, head: &LoopHead, block: &Block) -> Option<Ty> {
    let (ty, needed) = self.loop_values(head, block, Some(&Scope::new()), Self::expr)?;
    if needed { self.valid(ty) } else { None }
  }

  pub(super) fn loop_values(
    &mut self,
    head: &LoopHead,
    block: &Block,
    locals: Option<&Scope<'_>>,
    mut project: impl FnMut(&mut Self, &Expr, Option<&Scope<'_>>) -> Option<Ty>,
  ) -> Option<(Ty, bool)> {
    let mut values = Vec::new();
    self.visit_exits(head, block, locals, &mut |p, expr, scope| {
      let ty = match expr {
        Some(expr) => project(p, expr, scope),
        None => Some(Ty::NoneType),
      };
      let more = ty.as_ref().is_none_or(incomplete)
        || p.default_result == Some(&Ty::ByteArray) && ty == Some(Ty::Bytes);
      values.push(ty);
      more
    })?;
    if self.default_result == Some(&Ty::I32) && values.is_empty() {
      return Some((Ty::Never, false));
    }
    self.combine(values, |_, ty| ty)
  }

  pub(in crate::check) fn visit_exits(
    &mut self,
    head: &LoopHead,
    block: &Block,
    locals: Option<&Scope<'_>>,
    visit: Visit<'_, Self>,
  ) -> Option<bool> {
    let target = SearchTarget::Break {
      label: head.label(),
      local: true,
    };
    self.exit_block(block, locals, target, visit)
  }

  // A callback with explicit returns needs its result type before its
  // body can be checked. An overload at the tail can hide this type.
  // Visit returns in the same scopes as loop exits, skipping lambdas.
  pub(super) fn return_width(&mut self, expr: &Expr, scope: Option<&Scope<'_>>) -> Option<Ty> {
    let mut width = None;
    self.exit_expr(
      expr,
      scope,
      SearchTarget::Return,
      &mut |p, value, visible| {
        width = value.map(|value| match p.expr(value, visible) {
          Some(Ty::Int) => Ty::Int,
          _ => Ty::I32,
        });
        false
      },
    )?;
    width
  }

  fn exit_block(
    &mut self,
    block: &Block,
    locals: Option<&Scope<'_>>,
    target: SearchTarget<'_>,
    visit: Visit<'_, Self>,
  ) -> Option<bool> {
    self.walk_statements(&block.stmts, block.tail.as_deref(), locals, target, visit)
  }

  pub(in crate::check) fn local_column(
    mut self,
    name: &Ident,
    column: Column,
    rest: &[Stmt],
    tail: Option<&Expr>,
  ) -> Option<Ty> {
    // An incomplete local hides any prior binding. A later declaration
    // with the same spelling replaces this marker in its own scope.
    self.looking_for_column = true;
    let scope = Scope::from([(name.local_key(), LocalType::owned(Ty::Never, true))]);
    let mut ty = None;
    self.walk_statements(
      rest,
      tail,
      Some(&scope),
      SearchTarget::DictionaryColumn(name, column),
      &mut |p, value, visible| {
        ty = value.and_then(|e| p.expr(e, visible)).filter(usable_hint);
        ty.is_none()
      },
    )?;
    ty
  }

  fn walk_statements(
    &mut self,
    statements: &[Stmt],
    tail: Option<&Expr>,
    locals: Option<&Scope<'_>>,
    target: SearchTarget<'_>,
    visit: Visit<'_, Self>,
  ) -> Option<bool> {
    let mut visible = locals.and_then(|outer| self.nested_scope(outer));
    for statement in statements {
      self.remaining = self.remaining.checked_sub(1)?;
      if !self.exit_statement(&statement.value, visible.as_ref(), target, visit)? {
        return Some(false);
      }
      if let Some(names) = &mut visible
        && self.add_binding(statement, names).is_none()
      {
        // Continue to use literals even when local names are uncertain.
        visible = None;
      }
    }
    match tail {
      Some(e) => self.exit_expr(e, visible.as_ref(), target, visit),
      None => Some(true),
    }
  }

  fn exit_statement(
    &mut self,
    statement: &StmtKind,
    scope: Option<&Scope<'_>>,
    target: SearchTarget<'_>,
    visit: Visit<'_, Self>,
  ) -> Option<bool> {
    use StmtKind as S;
    if let SearchTarget::DictionaryColumn(name, Column::Value) = target
      && let S::AssignAccess(access, None, value) = statement
      && let ExprKind::Index(base, _) = &access.value
      && Self::is_dictionary_local(name, base, scope)
      && !visit(self, Some(value), scope)
    {
      return Some(false);
    }
    match statement {
      S::Return(value) if matches!(target, SearchTarget::Return) => {
        Some(visit(self, value.as_ref(), scope))
      }
      S::Break(label, value) => {
        if let Some(e) = value
          && !self.exit_expr(e, scope, target, visit)?
        {
          return Some(false);
        }
        Some(!target.accepts(label.as_ref()) || visit(self, value.as_ref(), scope))
      }
      S::Eval(e) | S::Return(Some(e)) | S::Assign(_, _, e) | S::Let { init: e, .. } => {
        self.exit_expr(e, scope, target, visit)
      }
      S::AssignAccess(access, _, value) => Some(
        self.exit_expr(access, scope, target, visit)?
          && self.exit_expr(value, scope, target, visit)?,
      ),
      S::LetElse(_, init, otherwise) => Some(
        self.exit_expr(init, scope, target, visit)?
          && self.exit_block(otherwise, scope, target, visit)?,
      ),
      S::While(label, test, body) => {
        let Some(outer) = target.nested(label.as_ref()) else {
          return Some(true);
        };
        // A lone boolean while test introduces no narrower binding.
        if let [Condition::Bool(expr)] = test.as_ref() {
          return Some(
            self.exit_expr(expr, scope, outer, visit)?
              && self.exit_block(body, scope, outer, visit)?,
          );
        }
        self.exit_branches(test, body, None, scope, outer, visit)
      }
      S::For(label, iteration, body) => {
        if !self.exit_source(iteration, scope, target, visit)? {
          return Some(false);
        }
        let Some(outer) = target.nested(label.as_ref()) else {
          return Some(true);
        };
        let mut names = scope.and_then(|locals| self.nested_scope(locals));
        self.add_iteration(iteration, &mut names);
        self.exit_block(body, names.as_ref(), outer, visit)
      }
      S::With(manager, binding, body) => {
        if !self.exit_expr(manager, scope, target, visit)? {
          return Some(false);
        }
        let mut names = scope.and_then(|locals| self.nested_scope(locals));
        if let Some(visible) = &mut names
          && binding.as_ref().is_some_and(|name| name.value != "_")
          && self
            .add_context(manager, binding.as_ref(), visible)
            .is_none()
        {
          names = None;
        }
        self.exit_block(body, names.as_ref(), target, visit)
      }
      S::Return(None) | S::Continue(_) => Some(true),
    }
  }

  fn exit_expr(
    &mut self,
    expr: &Expr,
    locals: Option<&Scope<'_>>,
    target: SearchTarget<'_>,
    visit: Visit<'_, Self>,
  ) -> Option<bool> {
    use ExprKind as E;
    self.remaining = self.remaining.checked_sub(1)?;
    if let SearchTarget::DictionaryColumn(name, column) = target
      && let Some(operand) = self.dictionary_operand(expr, locals, name, column)
      && !visit(self, Some(operand), locals)
    {
      return Some(false);
    }
    match &expr.value {
      E::Block(body) => self.exit_block(body, locals, target, visit),
      E::Loop(head, body) => match target.nested(head.label()) {
        Some(outer) => self.exit_block(body, locals, outer, visit),
        None => Some(true),
      },
      E::If(test, yes, no) => self.exit_branches(test, yes, no.as_deref(), locals, target, visit),
      E::Binary(op @ (Binary::And | Binary::Or), left, right) => {
        if !self.exit_expr(left, locals, target, visit)? {
          return Some(false);
        }
        let facts = self.boolean_bindings(left, locals);
        let visible = facts.as_ref().and_then(|(yes, no)| {
          self.extend_scope(locals?, if *op == Binary::And { yes } else { no })
        });
        self.exit_expr(right, visible.as_ref(), target, visit)
      }
      E::Match(subject, arms) => {
        if !self.exit_expr(subject, locals, target, visit)? {
          return Some(false);
        }
        let ty = self.expr(subject, locals);
        for arm in arms {
          self.remaining = self.remaining.checked_sub(1)?;
          let bindings = self.visible_bindings(ty.clone(), &arm.pattern, true);
          let mut names = bindings
            .as_ref()
            .and_then(|names| self.extend_scope(locals?, names));
          for test in &arm.guard {
            if !self.exit_expr(test.input(), names.as_ref(), target, visit)? {
              return Some(false);
            }
            if arm.has_guard_bindings() {
              self.add_test(test, &mut names);
            }
          }
          if !self.exit_expr(&arm.body, names.as_ref(), target, visit)? {
            return Some(false);
          }
        }
        Some(true)
      }
      E::Comprehension(output, generators) => {
        self.exit_comprehension(output, generators, locals, target, visit)
      }
      _ => {
        let mut more = Some(true);
        expr.value.visit_operands(|e| {
          more = self.exit_expr(e, locals, target, visit);
          more == Some(true)
        });
        more
      }
    }
  }

  fn exit_branches(
    &mut self,
    tests: &[Condition],
    yes: &Block,
    no: Option<&Expr>,
    locals: Option<&Scope<'_>>,
    target: SearchTarget<'_>,
    visit: Visit<'_, Self>,
  ) -> Option<bool> {
    let mut visible = locals.and_then(|scope| self.nested_scope(scope));
    let mut no_names = Vec::new();
    for test in tests {
      if !self.exit_expr(test.input(), visible.as_ref(), target, visit)? {
        return Some(false);
      }
      let failed = self.add_test(test, &mut visible);
      if tests.len() == 1 {
        no_names = failed;
      }
    }
    if !self.exit_block(yes, visible.as_ref(), target, visit)? {
      return Some(false);
    }
    if let Some(e) = no {
      let names = locals.and_then(|scope| self.extend_scope(scope, &no_names));
      return self.exit_expr(e, names.as_ref(), target, visit);
    }
    Some(true)
  }

  // The input and range bounds run before the new loop is in scope.
  fn exit_source(
    &mut self,
    iteration: &Iteration,
    locals: Option<&Scope<'_>>,
    target: SearchTarget<'_>,
    visit: Visit<'_, Self>,
  ) -> Option<bool> {
    if !self.exit_expr(&iteration.iter, locals, target, visit)? {
      return Some(false);
    }
    match &iteration.end {
      Some((_, end)) => self.exit_expr(end, locals, target, visit),
      None => Some(true),
    }
  }

  fn loop_item(&mut self, iteration: &Iteration, source: Ty, scope: &Scope<'_>) -> Option<Ty> {
    // Opaque preview markers can represent several possible owners.
    // A lexical function cannot rule out a method on one of them.
    if opaque(&source) {
      return None;
    }
    let span = iteration.protocol_span();
    let rows = if !source.can_supply_iteration() || self.builder.env.direct_cursor(&source) {
      source
    } else {
      self.protocol_result(&iteration.iter, source, span, "iter", scope)?
    };
    if rows.is_python() {
      let env = self.builder.env;
      return Some(env.python.loop_item(env.scopes, &rows, span));
    }
    if self.builder.env.is_cursor(&rows) {
      let step = self.protocol_result(&iteration.iter, rows.clone(), span, "next", scope)?;
      return step.step_item(&rows).cloned();
    }
    Self::row_type(rows)
  }

  pub(super) fn protocol_result(
    &mut self,
    expr: &Expr,
    source: Ty,
    span: Span,
    method: &str,
    scope: &Scope<'_>,
  ) -> Option<Ty> {
    use calls::ProtocolTarget;
    if opaque(&source) {
      return None;
    }
    let name = span.at(method.to_owned());
    let local = self.variable(&name, scope);
    let target = self
      .builder
      .protocol_target(&source, &name, local.is_some())
      .ok()??;
    match target {
      ProtocolTarget::Function(targets) => {
        let inputs = calls::Arguments::new(Some(expr), &[], &[], Some(source));
        self.target_result(&name, targets, inputs, scope)
      }
      ProtocolTarget::Local => match local? {
        Ty::Function(params, ret) if params.len() == 1 => Some(*ret),
        ty if ty.is_python() => Some(Ty::PyObject),
        _ => None,
      },
      ProtocolTarget::Field(_, Ty::Function(params, ret)) if params.is_empty() => Some(*ret),
      ProtocolTarget::Field(_, ty) if ty.is_python() => Some(Ty::PyObject),
      _ => None,
    }
  }

  fn add_iteration<'a>(&mut self, iteration: &'a Iteration, locals: &mut Option<Scope<'a>>) {
    let Some(names) = locals else { return };
    let ty = if iteration.end.is_some() {
      Some(Ty::I32)
    } else {
      self
        .expr(&iteration.iter, Some(names))
        .and_then(|source| self.loop_item(iteration, source, names))
    };
    let bindings = self.visible_bindings(ty, &iteration.pattern, false);
    if let Some(bindings) = bindings {
      names.extend(bindings);
    } else {
      *locals = None;
    }
  }

  // Each generator sees earlier rows and successful guards. In a
  // lookup, preserve the outer collection if an output is still opaque.
  pub(super) fn projection_type(
    &mut self,
    output: &Projection,
    generators: &[Generator],
    locals: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    let mut visible = locals.and_then(|scope| self.nested_scope(scope));
    for generator in generators {
      self.remaining = self.remaining.checked_sub(1 + generator.guards.len())?;
      self.add_iteration(&generator.iteration, &mut visible);
      for test in &generator.guards {
        self.add_test(test, &mut visible);
      }
    }
    let mut item = |expr| {
      self
        .expr(expr, visible.as_ref())
        .or_else(|| self.unknown_part())
    };
    Some(match output {
      Projection::List(value) => Ty::list(item(value)?),
      Projection::Set(value) => Ty::set(item(value)?, false),
      Projection::Dict(key, value) => Ty::dict(item(key)?, item(value)?),
    })
  }

  fn exit_comprehension(
    &mut self,
    output: &Projection,
    generators: &[Generator],
    locals: Option<&Scope<'_>>,
    mut target: SearchTarget<'_>,
    visit: Visit<'_, Self>,
  ) -> Option<bool> {
    let mut visible = locals.and_then(|scope| self.nested_scope(scope));
    for generator in generators {
      if !self.exit_source(&generator.iteration, visible.as_ref(), target, visit)? {
        return Some(false);
      }
      let Some(outer) = target.nested(None) else {
        return Some(true);
      };
      target = outer;
      self.add_iteration(&generator.iteration, &mut visible);
      for test in &generator.guards {
        if !self.exit_expr(test.input(), visible.as_ref(), target, visit)? {
          return Some(false);
        }
        self.add_test(test, &mut visible);
      }
    }
    let scope = visible.as_ref();
    match output {
      Projection::List(item) | Projection::Set(item) => self.exit_expr(item, scope, target, visit),
      Projection::Dict(k, v) => {
        Some(self.exit_expr(k, scope, target, visit)? && self.exit_expr(v, scope, target, visit)?)
      }
    }
  }
}
