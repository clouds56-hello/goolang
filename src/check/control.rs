use super::*;
use related::LocalType;

struct BranchTests<'a> {
  last: TestedCondition<'a>,
  // For a chain, earlier tests have already bound names for the
  // following tests. Only the successful body sees this environment.
  prior: Option<BTreeMap<String, Binding>>,
}

struct TestedCondition<'a> {
  test: Reg,
  pending: Option<patterns::PendingBindings<'a>>,
  narrow: Option<(&'a Ident, Reg, Vec<Ty>, usize)>,
}

impl TestedCondition<'_> {
  fn bind_success(&mut self, builder: &mut Builder<'_, '_>) -> Option<Value> {
    if let Some(bindings) = self.pending.take() {
      bindings.bind(builder);
    }
    let (name, reg, members, index) = self.narrow.as_ref()?;
    let value = builder.value(members[*index].clone(), Op::Field(*reg, 1));
    builder.bind(name, value.clone(), false);
    Some(value)
  }
}

impl Builder<'_, '_> {
  pub(super) fn block(&mut self, block: &Block, expected: Hint<'_>, tail: bool) -> Result<Value> {
    let saved = self.vars.clone();
    let mut diverges = false;
    for stmt in &block.stmts {
      if diverges {
        return Err(stmt.span.error("unreachable statement"));
      }
      diverges = self.stmt(stmt)?;
    }
    let result = if let Some(expr) = &block.tail {
      if diverges {
        return Err(expr.span.error("unreachable expression"));
      }
      self.expr_at(expr, expected, tail)?
    } else if diverges {
      Value::never()
    } else {
      let unit = self.unit();
      self.coerce(unit, expected.known(), block.span)?
    };
    self.vars = saved;
    Ok(result)
  }

  /// Returns whether control always leaves the surrounding block.
  fn stmt(&mut self, stmt: &Stmt) -> Result<bool> {
    match &stmt.value {
      StmtKind::Let { pattern, ty, init } => {
        let ty = ty.as_ref().map(|t| self.ty(t)).transpose()?;
        let value = self.expr(init, ty.as_ref())?;
        if value.ty == Ty::Never {
          return Ok(true);
        }
        self.bind_pattern(pattern, traversal::Row::Item(value))?;
      }
      StmtKind::LetElse(pattern, init, otherwise) => {
        let (success, pending) = self.pattern_condition(pattern, init)?;
        let (failure, value) = self.region(|b| b.block(otherwise, Hint::Value(None), false))?;
        if value.ty != Ty::Never {
          return Err(
            otherwise
              .span
              .error("the else block of a pattern binding must exit on every path")
              .help("Use return, break or continue. Use if let to handle both outcomes locally."),
          );
        }
        self.emit(Inst::If(success, vec![], failure));
        pending.bind(self);
      }
      StmtKind::Assign(name, _, rhs) | StmtKind::AssignIndex(name, _, rhs) => {
        let Some(var) = self.vars.get(&name.value).cloned() else {
          return Err(name.span.error(format!("unknown local `{}`", name.value)));
        };
        if matches!(stmt.value, StmtKind::AssignIndex(..)) && var.value.ty == Ty::Bytes {
          return Err(
            name
              .span
              .error("indexed assignment requires a bytearray, found bytes")
              .help(format!(
                "For a literal use `let mut {}: bytearray = b\"...\";`. For an existing value use `bytearray(value)`.",
                name.value
              )),
          );
        }
        if !var.mutable {
          return Err(
            name
              .span
              .error(format!("cannot assign to immutable `{}`", name.value))
              .help("Declare a mutable local with `let mut`."),
          );
        }
        let value = if let StmtKind::AssignIndex(_, index, _) = &stmt.value {
          let source = self.read(name)?;
          self.replace_byte(source, index, rhs, stmt.span)?
        } else if let StmtKind::Assign(_, Some(op), _) = &stmt.value {
          let a = self.read(name)?;
          let hint = (*op == Binary::Add && matches!(a.ty, Ty::List(_))).then_some(&a.ty);
          let b = self.expr(rhs, hint)?;
          let result = self.binary(*op, a, b, stmt.span)?;
          self.coerce(result, Some(&var.value.ty), stmt.span)?
        } else {
          self.expr(rhs, Some(&var.value.ty))?
        };
        self.emit(Inst::Set(var.value.reg, Op::Copy(value.reg)));
        return Ok(value.ty == Ty::Never);
      }
      StmtKind::Eval(expr) => return Ok(self.expr(expr, None)?.ty == Ty::Never),
      StmtKind::Return(expr) => {
        let ty = self.ret.clone().ok_or_else(|| {
          stmt
            .span
            .error("a lambda with inferred result needs a tail expression")
        })?;
        let val = if let Some(e) = expr {
          self.expr_at(e, Hint::Value(Some(&ty)), true)?
        } else {
          let unit = self.unit();
          self.coerce(unit, Some(&ty), stmt.span)?
        };
        if val.ty != Ty::Never {
          self.emit(Inst::Return(val.reg));
        }
        return Ok(true);
      }
      StmtKind::Break(label, value) => {
        self.break_loop(label.as_ref(), value.as_ref(), stmt.span)?;
        return Ok(true);
      }
      StmtKind::Continue(label) => {
        self.continue_loop(label.as_ref(), stmt.span)?;
        return Ok(true);
      }
      StmtKind::While(label, test, body) => {
        self.loop_region(|b| {
          b.name_loop(label.as_ref());
          if test.is_empty() {
            return Err(stmt.span.error("expected at least one condition"));
          }
          if let [Condition::Bool(expr)] = test.as_ref() {
            // A plain while test keeps its original local types.
            let passed = b.expr(expr, Some(&Ty::Bool))?.reg;
            b.emit(Inst::If(passed, vec![], vec![Inst::Break]));
          } else {
            for part in test {
              b.guard_test(part, Inst::Break)?;
            }
          }
          b.block(body, Hint::Value(Some(&Ty::Unit)), false)?;
          Ok(())
        })?;
      }
      StmtKind::For(label, iteration, body) => {
        self.for_binding(iteration, |b| {
          b.name_loop(label.as_ref());
          b.block(body, Hint::Value(Some(&Ty::Unit)), false)?;
          Ok(())
        })?;
      }
    }
    Ok(false)
  }

  pub(super) fn for_binding<T>(
    &mut self,
    iteration: &Iteration,
    body: impl FnOnce(&mut Self) -> Result<T>,
  ) -> Result<T> {
    let span = iteration.iter.span;
    let bind = |b: &mut Self, item| {
      b.bind_pattern(&iteration.pattern, item)?;
      body(b)
    };
    if let Some((inclusive, end)) = &iteration.end {
      let value = self.expr(&iteration.iter, None)?;
      let begin = self.coerce(value, Some(&Ty::I32), span)?;
      let end = self.expr(end, Some(&Ty::I32))?;
      self.for_range(begin.reg, end.reg, *inclusive, |b, value| {
        bind(b, traversal::Row::Item(value))
      })
    } else {
      let rows = self.iteration_rows(&iteration.iter, None)?;
      self.for_rows(rows, bind)
    }
  }

  fn for_range<T>(
    &mut self,
    start: Reg,
    end: Reg,
    inclusive: bool,
    body: impl FnOnce(&mut Self, Value) -> Result<T>,
  ) -> Result<T> {
    let next = self.op(Op::Copy(start));
    let step = self.op(Op::Int(1));
    let done = self.op(Op::Binary(
      if inclusive { Binary::Gt } else { Binary::Ge },
      next,
      end,
    ));
    self.loop_region(|b| {
      b.emit(Inst::If(done, vec![Inst::Break], vec![]));
      let current = b.value(Ty::I32, Op::Copy(next));
      // Test before the increment for inclusive ranges ending at i32::MAX.
      // Advance before the body so that continue always makes progress.
      if inclusive {
        b.emit(Inst::Set(done, Op::Binary(Binary::Eq, next, end)));
      }
      b.emit(Inst::Set(next, Op::Binary(Binary::Add, next, step)));
      if !inclusive {
        b.emit(Inst::Set(done, Op::Binary(Binary::Eq, next, end)));
      }
      body(b, current)
    })
  }

  pub(super) fn short_circuit(&mut self, op: Binary, lhs: &Expr, rhs: &Expr) -> Result<Value> {
    let a = self.expr(lhs, Some(&Ty::Bool))?;
    let result = self.value(Ty::Bool, Op::Copy(a.reg));
    let (body, _) = self.region(|b| {
      let v = b.expr(rhs, Some(&Ty::Bool))?;
      b.emit(Inst::Set(result.reg, Op::Copy(v.reg)));
      Ok(())
    })?;
    self.emit(if op == Binary::And {
      Inst::If(a.reg, body, vec![])
    } else {
      Inst::If(a.reg, vec![], body)
    });
    Ok(result)
  }

  pub(super) fn is_type(&mut self, expr: &Expr, ty: &Type) -> Result<(Value, Value, usize)> {
    let value = self.expr(expr, None)?;
    let member = self.ty(ty)?;
    let Ty::Union(types) = &value.ty else {
      return Err(expr.span.error("the left operand of `is` must be a union"));
    };
    let index = types.iter().position(|t| t == &member).ok_or_else(|| {
      ty.span
        .error(format!("{member} is not a member of {}", value.ty))
    })?;
    let tag = self.op(Op::Field(value.reg, 0));
    let target = self.op(Op::Int(index as i32));
    let test = self.value(Ty::Bool, Op::Binary(Binary::Eq, tag, target));
    Ok((test, value, index))
  }

  fn test_condition<'a>(&mut self, cond: &'a Condition) -> Result<TestedCondition<'a>> {
    let mut narrow = None;
    let mut pending = None;
    let test = match cond {
      Condition::Let(pattern, expr) => {
        let (success, bindings) = self.pattern_condition(pattern, expr)?;
        pending = Some(bindings);
        success
      }
      Condition::Bool(cond) if let ExprKind::Is(expr, ty) = &cond.value => {
        let (test, val, index) = self.is_type(expr, ty)?;
        if let ExprKind::Var(name) = &expr.value
          && self.vars.get(&name.value).is_some_and(|v| !v.mutable)
          && let Ty::Union(members) = val.ty
        {
          narrow = Some((name, val.reg, members, index));
        }
        test.reg
      }
      Condition::Bool(cond) => self.expr(cond, Some(&Ty::Bool))?.reg,
    };
    Ok(TestedCondition {
      test,
      pending,
      narrow,
    })
  }

  // A later test runs with the previous test's bindings in scope. Keep
  // one boolean for the whole chain. Each guarded region writes it at
  // most once and a false value skips all remaining regions.
  fn branch_tests<'a>(
    &mut self,
    conditions: &'a [Condition],
    span: Span,
  ) -> Result<BranchTests<'a>> {
    let Some((first, rest)) = conditions.split_first() else {
      return Err(span.error("expected at least one condition"));
    };
    let mut current = self.test_condition(first)?;
    if rest.is_empty() {
      return Ok(BranchTests {
        last: current,
        prior: None,
      });
    }
    let outer = self.vars.clone();
    let passed = self.op(Op::Copy(current.test));
    for next in rest {
      let start = self.code.len();
      current.bind_success(self);
      current = self.test_condition(next)?;
      self.emit(Inst::Set(passed, Op::Copy(current.test)));
      let body = self.code.split_off(start);
      self.emit(Inst::If(passed, body, vec![]));
    }
    current.test = passed;
    let visible = std::mem::replace(&mut self.vars, outer);
    Ok(BranchTests {
      last: current,
      prior: Some(visible),
    })
  }

  // A match arm already has its own lexical region. A failed guard
  // leaves that region without running the body or marking a match.
  pub(super) fn guarded_arm<T>(
    &mut self,
    arm: &Arm,
    body: impl FnOnce(&mut Self) -> Result<T>,
  ) -> Result<T> {
    if arm.guard.is_empty() {
      return body(self);
    }
    let BranchTests {
      last: mut condition,
      prior,
    } = self.branch_tests(&arm.guard, arm.pattern.span)?;
    let start = self.code.len();
    if let Some(visible) = prior {
      self.vars = visible;
    }
    if arm.has_guard_bindings() {
      condition.bind_success(self);
    }
    let result = body(self)?;
    let code = self.code.split_off(start);
    self.emit(Inst::If(condition.test, code, vec![]));
    Ok(result)
  }

  pub(super) fn guard_test(&mut self, guard: &Condition, failure: Inst) -> Result<()> {
    let mut condition = self.test_condition(guard)?;
    self.emit(Inst::If(condition.test, vec![], vec![failure]));
    condition.bind_success(self);
    Ok(())
  }

  pub(super) fn branch(
    &mut self,
    cond: &[Condition],
    yes: &Block,
    no: Option<&Expr>,
    expected: Hint<'_>,
    tail: bool,
  ) -> Result<Value> {
    let BranchTests {
      last: mut condition,
      prior,
    } = self.branch_tests(cond, yes.span)?;
    let single = prior.is_none();
    let hint = if matches!(expected, Hint::Value(None))
      && let Some(other) = no
    {
      let mut yes_names = related::Scope::new();
      if let Some(vars) = &prior {
        for (name, binding) in vars {
          if self.vars.get(name).is_none_or(|outer| {
            outer.value.reg != binding.value.reg || outer.outer != binding.outer
          }) {
            yes_names.insert(
              name,
              LocalType::borrowed(&binding.value.ty, binding.mutable),
            );
          }
        }
      }
      if let Some(pending) = &condition.pending {
        yes_names.extend(pending.types());
      }
      let mut no_names = related::Scope::new();
      if let Some((name, _, members, index)) = &condition.narrow {
        yes_names.insert(&name.value, LocalType::borrowed(&members[*index], false));
        if single {
          let mut types = members.clone();
          types.remove(*index);
          no_names.insert(&name.value, LocalType::owned(Ty::union(types), false));
        }
      }
      related::Preview::new(self).related([true, false], |preview, then| {
        if then {
          preview.block(yes, Some(&yes_names))
        } else {
          preview.expr(other, Some(&no_names))
        }
      })
    } else {
      None
    };
    let expected = expected.or(hint.as_ref());
    let result = self.new_reg();
    let mut when_true = None;
    let mut when_false = None;
    let (yes_body, yes_ty) = self.region(|b| {
      if let Some(visible) = prior {
        b.vars = visible;
      }
      when_true = condition.bind_success(b);
      let value = b.block(
        yes,
        if no.is_none() {
          Hint::Value(Some(&Ty::Unit))
        } else {
          expected
        },
        tail && no.is_some(),
      )?;
      if value.ty != Ty::Never {
        b.emit(Inst::Set(result, Op::Copy(value.reg)));
      }
      Ok(value.ty)
    })?;
    // A failed chain gives no information about which test failed.
    if !single {
      condition.narrow = None;
    }
    let (no_body, no_ty) = self.region(|b| {
      if let Some((name, reg, members, index)) = &condition.narrow
        && (no.is_some() || yes_ty == Ty::Never)
      {
        let mut remaining = members.clone();
        remaining.remove(*index);
        let v = if remaining.len() == 1 {
          b.value(remaining.pop().unwrap(), Op::Field(*reg, 1))
        } else {
          b.retag(*reg, members, &remaining)
        };
        when_false = Some(v.clone());
        b.bind(name, v, false);
      }
      let value = if let Some(e) = no {
        b.expr_at(
          e,
          expected.or((yes_ty != Ty::Never).then_some(&yes_ty)),
          tail,
        )?
      } else {
        b.unit()
      };
      if value.ty != Ty::Never {
        b.emit(Inst::Set(result, Op::Copy(value.reg)));
      }
      Ok(value.ty)
    })?;
    self.emit(Inst::If(condition.test, yes_body, no_body));
    // If only one branch reaches the continuation, its original immutable
    // binding is still valid there. Retain that projection, never a name
    // shadowed inside the branch or a mutable variable.
    if let Some((name, ..)) = condition.narrow {
      let surviving = match (&yes_ty, &no_ty) {
        (Ty::Never, Ty::Never) => None,
        (Ty::Never, _) => when_false,
        (_, Ty::Never) => when_true,
        _ => None,
      };
      if let Some(value) = surviving {
        self.bind(name, value, false);
      }
    }
    Ok(Value {
      reg: result,
      ty: if yes_ty == Ty::Never { no_ty } else { yes_ty },
    })
  }
}
