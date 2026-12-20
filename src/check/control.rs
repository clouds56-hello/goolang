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
  narrow: Option<Narrowing<'a>>,
}

pub(super) struct Narrowing<'a> {
  name: &'a Ident,
  reg: Reg,
  members: Vec<Ty>,
  index: usize,
  negated: bool,
}

impl Narrowing<'_> {
  fn remaining(&self) -> Vec<Ty> {
    let mut types = self.members.clone();
    types.remove(self.index);
    types
  }

  fn projected_type(&self, success: bool) -> LocalType<'_> {
    if success != self.negated {
      LocalType::borrowed(&self.members[self.index], false)
    } else {
      LocalType::owned(Ty::union(self.remaining()), false)
    }
  }

  fn bind(&self, builder: &mut Builder<'_, '_>, success: bool) -> Value {
    let value = if success != self.negated {
      builder.value(self.members[self.index].clone(), Op::Field(self.reg, 1))
    } else {
      let mut remaining = self.remaining();
      if remaining.len() == 1 {
        builder.value(remaining.pop().unwrap(), Op::Field(self.reg, 1))
      } else {
        builder.retag(self.reg, &self.members, &remaining)
      }
    };
    builder.bind(self.name, value.clone(), false);
    value
  }
}

impl TestedCondition<'_> {
  fn bind_success(&mut self, builder: &mut Builder<'_, '_>) -> Option<Value> {
    if let Some(bindings) = self.pending.take() {
      bindings.bind(builder);
    }
    Some(self.narrow.as_ref()?.bind(builder, true))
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
      StmtKind::Assign(name, op, rhs) => {
        return self.assign(name, Target::Local(*op), rhs, stmt.span);
      }
      StmtKind::AssignAccess(access, op, rhs) => {
        return self.assign_access(access, *op, rhs, stmt.span);
      }
      StmtKind::Eval(expr) => return Ok(self.expr(expr, None)?.ty == Ty::Never),
      StmtKind::Return(expr) => {
        let ty = self.ret.clone().ok_or_else(|| {
          stmt
            .span
            .error("`return` in a lambda needs a known result type")
            .help("Declare the result on the lambda, for example `(x: i32) -> i32 { return x; }`.")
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

  pub(super) fn is_test<'a>(
    &mut self,
    expr: &'a Expr,
    target: &IsTarget,
    negated: bool,
  ) -> Result<(Value, Option<Narrowing<'a>>)> {
    let value = self.expr(expr, None)?;
    if value.ty == Ty::PyObject {
      let same = self.python_identity(value.reg, target)?;
      let reg = if negated {
        self.op(Op::Unary(Unary::Not, same))
      } else {
        same
      };
      return Ok((Value { ty: Ty::Bool, reg }, None));
    }

    let IsTarget::TypeOrName(ty) = target else {
      return Err(
        expr
          .span
          .error("a Boolean singleton test requires a PyObject"),
      );
    };
    let Ty::Union(types) = &value.ty else {
      return Err(
        expr
          .span
          .error("the left operand of `is` must be a union or PyObject"),
      );
    };
    let member = self.ty(ty)?;
    let index = types.iter().position(|t| t == &member).ok_or_else(|| {
      ty.span
        .error(format!("{member} is not a member of {}", value.ty))
    })?;
    let tag = self.op(Op::Field(value.reg, 0));
    let expected = self.op(Op::Int(index as i32));
    let op = if negated { Binary::Ne } else { Binary::Eq };
    let test = self.value(Ty::Bool, Op::Binary(op, tag, expected));
    let narrow = if let ExprKind::Var(name) = &expr.value
      && self
        .vars
        .get(name.local_key().as_ref())
        .is_some_and(|v| !v.mutable)
      && let Ty::Union(members) = value.ty
    {
      Some(Narrowing {
        name,
        reg: value.reg,
        members,
        index,
        negated,
      })
    } else {
      None
    };
    Ok((test, narrow))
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
      Condition::Bool(cond) if let ExprKind::Is(expr, target, negated) = &cond.value => {
        let (test, refined) = self.is_test(expr, target, *negated)?;
        narrow = refined;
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
      if let Some(refined) = &condition.narrow {
        yes_names.insert(refined.name.local_key(), refined.projected_type(true));
        if single {
          no_names.insert(refined.name.local_key(), refined.projected_type(false));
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
      if let Some(refined) = &condition.narrow
        && (no.is_some() || yes_ty == Ty::Never)
      {
        when_false = Some(refined.bind(b, false));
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
    if let Some(Narrowing { name, .. }) = condition.narrow {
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
