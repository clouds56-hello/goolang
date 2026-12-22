use super::*;
use assignment::Target;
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
  facts: conditions::Facts<'a>,
}

impl TestedCondition<'_> {
  fn bind_success(&mut self, builder: &mut Builder<'_, '_>) {
    if let Some(bindings) = self.pending.take() {
      bindings.bind(builder);
    }
    conditions::bind(builder, &mut self.facts.yes);
  }
}

impl Builder<'_, '_> {
  pub(super) fn block(&mut self, block: &Block, expected: Hint<'_>, tail: bool) -> Result<Value> {
    let saved = self.vars.clone();
    let mut diverges = false;
    for (index, stmt) in block.stmts.iter().enumerate() {
      if diverges {
        return Err(stmt.span.error("unreachable statement"));
      }
      diverges = self.stmt(stmt, &block.stmts[index + 1..], block.tail.as_deref())?;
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
      self.finish_value(unit, expected, block.span)?
    };
    self.vars = saved;
    if let Some(facts) = &mut self.generated.inspection {
      facts.block(block, &result.ty, self.generics);
    }
    Ok(result)
  }

  /// Returns whether control always leaves the surrounding block.
  fn stmt(&mut self, stmt: &Stmt, rest: &[Stmt], tail: Option<&Expr>) -> Result<bool> {
    match &stmt.value {
      StmtKind::Let { pattern, ty, init } => {
        let value = self.local_value(pattern, ty.as_ref(), init, rest, tail)?;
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
      StmtKind::Assign(name, op, rhs) => {
        return self.assign(name, Target::Local(*op), rhs, stmt.span);
      }
      StmtKind::AssignAccess(access, op, rhs) => {
        return self.assign_access(access, *op, rhs, stmt.span);
      }
      StmtKind::Eval(expr) => return Ok(self.expr(expr, None)?.ty == Ty::Never),
      StmtKind::Return(expr) => {
        let ty = self.ret.clone();
        let hint = if self.inferred.is_some() {
          Hint::InferReturn
        } else if let Some(ty) = &ty {
          Hint::returning(Some(ty))
        } else {
          return Err(
            stmt
              .span
              .error("`return` in a lambda needs a known result type")
              .help(
                "Declare the result on the lambda, for example `(x: i32) -> i32 { return x; }`.",
              ),
          );
        };
        let val = if let Some(e) = expr {
          self.expr_at(e, hint, true)?
        } else {
          let unit = self.unit();
          self.finish_value(unit, hint, stmt.span)?
        };
        if val.ty != Ty::Never {
          self.transfer(Transfer::Return(val.reg));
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
      StmtKind::With(manager, name, body) => {
        return self.with_block(manager, name.as_ref(), body, stmt.span);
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
          b.block(body, Hint::Value(Some(&Ty::NoneType)), false)?;
          Ok(())
        })?;
      }
      StmtKind::For(label, iteration, body) => {
        self.for_binding(iteration, |b| {
          b.name_loop(label.as_ref());
          b.block(body, Hint::Value(Some(&Ty::NoneType)), false)?;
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
      self.for_source(iteration, bind)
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

  fn test_condition<'a>(&mut self, cond: &'a Condition) -> Result<TestedCondition<'a>> {
    let mut pending = None;
    let (test, facts) = match cond {
      Condition::Let(pattern, expr) => {
        let (success, bindings) = self.pattern_condition(pattern, expr)?;
        pending = Some(bindings);
        (success, conditions::Facts::default())
      }
      Condition::Bool(cond) => self.boolean(cond)?,
    };
    Ok(TestedCondition {
      test,
      pending,
      facts,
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
              name.as_str().into(),
              LocalType::borrowed(&binding.value.ty, binding.mutable),
            );
          }
        }
      }
      if let Some(pending) = &condition.pending {
        yes_names.extend(pending.types());
      }
      let mut no_names = related::Scope::new();
      for p in &condition.facts.yes {
        yes_names.insert(p.name.local_key(), LocalType::borrowed(&p.ty, false));
      }
      if single {
        for p in &condition.facts.no {
          no_names.insert(p.name.local_key(), LocalType::borrowed(&p.ty, false));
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
    let (yes_body, yes_ty) = self.region(|b| {
      if let Some(visible) = prior {
        b.vars = visible;
      }
      condition.bind_success(b);
      let value = b.block(
        yes,
        if no.is_none() && !matches!(expected, Hint::With) {
          Hint::Value(Some(&Ty::NoneType))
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
    let (no_body, no_ty) = self.region(|b| {
      if single && (no.is_some() || yes_ty == Ty::Never) {
        conditions::bind(b, &mut condition.facts.no);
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
    if single {
      match (&yes_ty, &no_ty) {
        (Ty::Never, Ty::Never) => (),
        (Ty::Never, _) => conditions::bind(self, &mut condition.facts.no),
        (_, Ty::Never) => conditions::bind(self, &mut condition.facts.yes),
        _ => (),
      }
    }
    Ok(Value {
      reg: result,
      ty: if yes_ty == Ty::Never { no_ty } else { yes_ty },
    })
  }
}
