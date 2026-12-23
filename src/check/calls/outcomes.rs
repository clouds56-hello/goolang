//! Operations shared by nullable unions and tagged Results.
//! Evaluate argument expressions before branching, but only read a payload
//! or invoke a recovery callback on the branch that needs it.

use super::*;
use crate::types::Outcome;

enum Fallback {
  Value(Reg),
  Function(Reg),
}

impl Fallback {
  fn resolve(self, b: &mut Builder<'_, '_>, error: Option<Reg>) -> Reg {
    match self {
      Self::Value(reg) => reg,
      Self::Function(f) => b.invoke_payload(f, error),
    }
  }
}

impl Builder<'_, '_> {
  pub(in crate::check) fn object_presence(ty: &Ty, name: &str) -> bool {
    *ty == Ty::PyObject && matches!(name, "is_none" | "is_some")
  }

  pub(in crate::check) fn outcome_arity(name: &str) -> Option<usize> {
    match name {
      "is_some" | "is_none" | "is_ok" | "is_err" | "ok" | "err" => Some(1),
      "unwrap_or" | "unwrap_or_else" | "ok_or" | "ok_or_else" | "map" | "map_err" | "filter"
      | "and_then" | "or_else" => Some(2),
      _ => None,
    }
  }

  pub(super) fn outcome_call(
    &mut self,
    name: &str,
    input: Input,
    args: &[Expr],
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
    let (ty, source) = match input {
      Input::Value(value) if Self::object_presence(&value.ty, name) => {
        return Ok(self.python_presence(value.reg, name));
      }
      Input::Value(value) => (value.ty, Some(value.reg)),
      Input::Rows(rows) => (Ty::list(rows.elem), None),
    };
    let invalid = |family: &str| span.error(format!("`{name}` requires {family}, found {ty}"));
    if ty == Ty::NoneType {
      match name {
        "is_some" | "is_none" => return Ok(self.value(Ty::Bool, Op::Bool(name == "is_none"))),
        "unwrap_or" | "unwrap_or_else" => {
          let (fallback, ty) = self.fallback(&args[0], name == "unwrap_or_else", None, expected)?;
          return Ok(Value {
            ty,
            reg: fallback.resolve(self, None),
          });
        }
        "ok_or" | "ok_or_else" => {
          let target = context::unique(expected, Ty::result_parts);
          let (fallback, error) =
            self.fallback(&args[0], name == "ok_or_else", None, target.map(|(_, e)| e))?;
          let tag = self.op(Op::Int(1));
          let error_value = fallback.resolve(self, None);
          let ty = Ty::result(target.map_or(Ty::NoneType, |(s, _)| s.clone()), error);
          return Ok(self.value(ty, Op::Pack(vec![tag, error_value])));
        }
        _ => {}
      }
    }
    let outcome = ty.outcome().zip(source);
    let valid = match name {
      "is_some" | "is_none" | "ok_or" | "ok_or_else" | "filter" => outcome
        .filter(|(out, _)| out.error.is_none())
        .ok_or_else(|| invalid("Option")),
      "is_ok" | "is_err" | "ok" | "err" | "map_err" => outcome
        .filter(|(out, _)| out.error.is_some())
        .ok_or_else(|| invalid("Result")),
      _ => outcome.ok_or_else(|| invalid("Option or Result")),
    };
    let (outcome, source) = valid?;
    let (success, error) = (&outcome.success, outcome.error);
    let tag = self.failure_test(source, &outcome);
    match name {
      "flatten" => self.flatten_result(&ty, source, tag, span),
      "is_some" | "is_none" | "is_ok" | "is_err" => {
        let failed = matches!(name, "is_none" | "is_err");
        let wanted = self.op(Op::Int(i32::from(failed)));
        Ok(self.value(Ty::Bool, Op::Binary(Binary::Eq, tag, wanted)))
      }
      "unwrap_or" | "unwrap_or_else" => {
        let (fallback, _) =
          self.fallback(&args[0], name == "unwrap_or_else", error, Some(success))?;
        Ok(self.select_outcome(
          tag,
          success.clone(),
          |b| Op::Copy(b.success_payload(source, &outcome)),
          |b| Op::Copy(fallback.resolve(b, error.map(|_| source))),
        ))
      }
      "ok_or" | "ok_or_else" => {
        let hint = context::unique(expected, |ty| ty.outcome()?.error);
        let (fallback, error) = self.fallback(&args[0], name == "ok_or_else", None, hint)?;
        Ok(self.select_outcome(
          tag,
          Ty::result(success.clone(), error),
          |b| {
            let value = b.option_payload(source, success);
            Op::Pack(vec![b.op(Op::Int(0)), value])
          },
          |b| {
            let error = fallback.resolve(b, None);
            let tag = b.op(Op::Int(1));
            Op::Pack(vec![tag, error])
          },
        ))
      }
      "ok" | "err" => {
        let (active, elem) = if name == "ok" {
          (self.op(Op::Unary(Unary::Not, tag)), success)
        } else {
          (tag, error.expect("checked Result"))
        };
        self.optional(active, elem.clone(), |b| Ok(b.op(Op::Field(source, 1))))
      }
      "map" | "filter" | "map_err" | "and_then" | "or_else" => {
        self.transform_outcome(name, source, tag, outcome, &args[0], expected)
      }
      _ => unreachable!(),
    }
  }

  // Read only the active payload. An inner error union can require
  // different tags after its members are merged with the outer error.
  fn flatten_result(&mut self, ty: &Ty, source: Reg, tag: Reg, span: Span) -> Result<Value> {
    let target = ty
      .flattened_result()
      .ok_or_else(|| span.error(format!("flatten requires a nested Result, found {ty}")))?;
    target.validate(false, span)?;
    let (inner, outer_error) = ty.result_parts().unwrap();
    let (_, error) = target.result_parts().unwrap();
    let dest = self.new_reg();
    let (ok, ()) = self.region(|b| {
      let value = b.value(inner.clone(), Op::Field(source, 1));
      let value = b.finish_value(value, Hint::Returning(&target), span)?;
      b.emit(Inst::Set(dest, Op::Copy(value.reg)));
      Ok(())
    })?;
    let (err, ()) = self.region(|b| {
      let op = if outer_error == error {
        Op::Copy(source)
      } else {
        let payload = b.value(outer_error.clone(), Op::Field(source, 1));
        let payload = b.coerce(payload, Some(error), span)?;
        Op::Pack(vec![tag, payload.reg])
      };
      b.emit(Inst::Set(dest, op));
      Ok(())
    })?;
    self.emit(Inst::If(tag, err, ok));
    Ok(Value {
      ty: target,
      reg: dest,
    })
  }

  fn invoke_payload(&mut self, function: Reg, input: Option<Reg>) -> Reg {
    let args = input
      .into_iter()
      .map(|r| self.op(Op::Field(r, 1)))
      .collect();
    self.op(Op::Invoke(function, args))
  }

  fn transform_outcome(
    &mut self,
    name: &str,
    source: Reg,
    tag: Reg,
    input: Outcome<'_>,
    arg: &Expr,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let on_error = matches!(name, "map_err" | "or_else");
    let param = if on_error {
      input.error
    } else {
      Some(&input.success)
    };
    let compatible = |ty: &Ty| {
      ty.outcome().is_some_and(|out| {
        if on_error {
          input.error.is_some() == out.error.is_some() && input.success == out.success
        } else {
          input.error == out.error
        }
      })
    };
    let target = context::unique(expected, |ty| compatible(ty).then_some(ty));
    let hint = match name {
      "map" => target.and_then(Ty::outcome).map(|out| out.success),
      "map_err" => target
        .and_then(Ty::outcome)
        .and_then(|out| out.error.cloned()),
      "filter" => Some(Ty::Bool),
      "or_else" if input.error.is_none() => Some(Ty::option(input.success.clone())),
      _ => target
        .cloned()
        .or_else(|| self.chain_hint(arg, &input, on_error)),
    };
    let (function, returned) =
      self.callback(arg, param.map_or(&[][..], std::slice::from_ref), hint)?;
    let ty = match name {
      "map" => input.with_success(returned.clone()),
      "map_err" => Ty::result(input.success.clone(), returned.clone()),
      "filter" => Ty::option(input.success.clone()),
      _ if compatible(&returned)
        || (!on_error && input.error.is_none() && returned == Ty::NoneType) =>
      {
        returned.clone()
      }
      _ => {
        let required = match (on_error, input.error) {
          (_, None) => "Option<_>".to_string(),
          (false, Some(error)) => format!("Result<_, {error}>"),
          (true, Some(_)) => format!("Result<{}, _>", input.success),
        };
        return Err(arg.span.error(format!(
          "`{name}` needs a callback returning {required}, found {returned}"
        )));
      }
    };
    let transform = |b: &mut Self| {
      let value = if !on_error && input.error.is_none() {
        let payload = b.option_payload(source, &input.success);
        b.op(Op::Invoke(function, vec![payload]))
      } else {
        b.invoke_payload(function, param.map(|_| source))
      };
      match name {
        "map" if input.error.is_none() => b.option_some(value, &returned),
        "map" | "map_err" => {
          let tag = b.op(Op::Int(i32::from(on_error)));
          Op::Pack(vec![tag, value])
        }
        "filter" => {
          let result = b.op(Op::Copy(source));
          let clear = Inst::Set(result, b.option_none(&input.success));
          b.emit(Inst::If(value, vec![], vec![clear]));
          Op::Copy(result)
        }
        _ => Op::Copy(value),
      }
    };
    let keep = |b: &mut Self| {
      if input.error.is_none() && !on_error && name != "filter" {
        b.option_none(&returned)
      } else {
        Op::Copy(source)
      }
    };
    Ok(if on_error {
      self.select_outcome(tag, ty, keep, transform)
    } else {
      self.select_outcome(tag, ty, transform, keep)
    })
  }

  fn fallback(
    &mut self,
    arg: &Expr,
    lazy: bool,
    error: Option<&Ty>,
    expected: Option<&Ty>,
  ) -> Result<(Fallback, Ty)> {
    if lazy {
      let params = error.map_or(&[][..], std::slice::from_ref);
      let (func, ret) = self.callback(arg, params, expected.cloned())?;
      Ok((Fallback::Function(func), ret))
    } else {
      let value = self.expr(arg, expected)?;
      Ok((Fallback::Value(value.reg), value.ty))
    }
  }

  fn select_outcome(
    &mut self,
    tag: Reg,
    ty: Ty,
    success: impl FnOnce(&mut Self) -> Op,
    failure: impl FnOnce(&mut Self) -> Op,
  ) -> Value {
    let result = self.new_reg();
    let (yes, ()) = self.scoped(|b| {
      let op = success(b);
      b.emit(Inst::Set(result, op));
    });
    let (no, ()) = self.scoped(|b| {
      let op = failure(b);
      b.emit(Inst::Set(result, op));
    });
    self.emit(Inst::If(tag, no, yes));
    Value { reg: result, ty }
  }
}
