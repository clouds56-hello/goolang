use super::*;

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
  pub(super) fn block(
    &mut self,
    block: &Block,
    expected: Option<&Ty>,
    tail: bool,
  ) -> Result<Value> {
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
      self.coerce(unit, expected, block.span)?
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
        self.bind_pattern(pattern, value)?;
      }
      StmtKind::LetElse(pattern, init, otherwise) => {
        let (success, pending) = self.pattern_condition(pattern, init)?;
        let (failure, value) = self.region(|b| b.block(otherwise, None, false))?;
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
          let b = self.expr(rhs, None)?;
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
          self.expr_at(e, Some(&ty), true)?
        } else {
          let unit = self.unit();
          self.coerce(unit, Some(&ty), stmt.span)?
        };
        if val.ty != Ty::Never {
          self.emit(Inst::Return(val.reg));
        }
        return Ok(true);
      }
      StmtKind::Break | StmtKind::Continue => {
        if self.loops == 0 {
          return Err(stmt.span.error("loop control outside a loop"));
        }
        self.emit(if matches!(stmt.value, StmtKind::Break) {
          Inst::Break
        } else {
          Inst::Continue
        });
        return Ok(true);
      }
      StmtKind::While(test, body) => {
        self.loop_region(|b| {
          let (success, pending) = match test {
            Condition::Bool(test) => (b.expr(test, Some(&Ty::Bool))?.reg, None),
            Condition::Let(pattern, expr) => {
              let (success, bindings) = b.pattern_condition(pattern, expr)?;
              (success, Some(bindings))
            }
          };
          b.emit(Inst::If(success, vec![], vec![Inst::Break]));
          if let Some(bindings) = pending {
            bindings.bind(b);
          }
          b.block(body, Some(&Ty::Unit), false)?;
          Ok(())
        })?;
      }
      StmtKind::For(iteration, body) => {
        self.for_binding(iteration, |b| {
          b.block(body, Some(&Ty::Unit), false)?;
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
    let value = self.expr(&iteration.iter, None)?;
    let span = iteration.iter.span;
    let bind = |b: &mut Self, item| {
      b.bind_pattern(&iteration.pattern, item)?;
      body(b)
    };
    if let Some((inclusive, end)) = &iteration.end {
      let begin = self.coerce(value, Some(&Ty::I32), span)?;
      let end = self.expr(end, Some(&Ty::I32))?;
      self.for_range(begin.reg, end.reg, *inclusive, bind)
    } else {
      let seq = self.iterable(value, span)?;
      let (elem, length) = self.sequence(&seq, span)?;
      self.for_elements(&seq, elem, length, bind)
    }
  }

  fn loop_region<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
    self.loops += 1;
    let (body, result) = self.region(f)?;
    self.loops -= 1;
    self.emit(Inst::Loop(body));
    Ok(result)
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

  pub(super) fn for_elements<T>(
    &mut self,
    seq: &Value,
    elem: Ty,
    length: Reg,
    f: impl FnOnce(&mut Self, Value) -> Result<T>,
  ) -> Result<T> {
    let next = self.op(Op::Int(0));
    let step = self.op(Op::Int(1));
    let cursor = (seq.ty == Ty::Str).then(|| self.op(Op::Int(0)));
    self.loop_region(|b| {
      let done = b.op(Op::Binary(Binary::Ge, next, length));
      b.emit(Inst::If(done, vec![Inst::Break], vec![]));
      let item = if let Some(cursor) = cursor {
        // Offset is measured in the target's native storage units.
        // Reading a scalar advances by 1 in Python or 1..4 UTF-8 bytes in Wasm.
        let ch = b.value(Ty::Str, Op::ReadScalar(seq.reg, cursor));
        let size = b.op(Op::Length(ch.reg));
        b.emit(Inst::Set(cursor, Op::Binary(Binary::Add, cursor, size)));
        ch
      } else {
        b.element(seq, elem, next)
      };
      b.emit(Inst::Set(next, Op::Binary(Binary::Add, next, step)));
      f(b, item)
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

  pub(super) fn filter_iteration(&mut self, guard: &Condition) -> Result<()> {
    let mut condition = self.test_condition(guard)?;
    self.emit(Inst::If(condition.test, vec![], vec![Inst::Continue]));
    condition.bind_success(self);
    Ok(())
  }

  pub(super) fn branch(
    &mut self,
    cond: &Condition,
    yes: &Block,
    no: Option<&Expr>,
    expected: Option<&Ty>,
    tail: bool,
  ) -> Result<Value> {
    let mut condition = self.test_condition(cond)?;
    let hint = if expected.is_none()
      && let Some(other) = no
    {
      let mut yes_names = condition
        .pending
        .as_ref()
        .map(|p| p.types())
        .unwrap_or_default();
      let mut no_names = related::Scope::new();
      let remaining;
      if let Some((name, _, members, index)) = &condition.narrow {
        yes_names.insert(&name.value, &members[*index]);
        let mut types = members.clone();
        types.remove(*index);
        remaining = Ty::union(types);
        no_names.insert(&name.value, &remaining);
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
      when_true = condition.bind_success(b);
      let value = b.block(
        yes,
        if no.is_none() {
          Some(&Ty::Unit)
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
