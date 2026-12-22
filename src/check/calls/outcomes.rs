//! Operations on the two prelude enums. Both use tag zero for success.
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
      Input::Value(value) => (value.ty, Some(value.reg)),
      Input::Rows(rows) => (Ty::list(rows.elem), None),
    };
    let invalid = |family: &str| span.error(format!("`{name}` requires {family}, found {ty}"));
    if ty == Ty::NoneType && matches!(name, "is_some" | "is_none") {
      return Ok(self.value(Ty::Bool, Op::Bool(name == "is_none")));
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
    let (outcome @ Outcome { success, error }, source) = valid?;
    match name {
      "is_some" | "is_none" | "is_ok" | "is_err" => {
        let failed = matches!(name, "is_none" | "is_err");
        let tag = self.op(Op::Field(source, 0));
        let wanted = self.op(Op::Int(i32::from(failed)));
        Ok(self.value(Ty::Bool, Op::Binary(Binary::Eq, tag, wanted)))
      }
      "unwrap_or" | "unwrap_or_else" => {
        let (fallback, _) =
          self.fallback(&args[0], name == "unwrap_or_else", error, Some(success))?;
        Ok(self.select_outcome(
          source,
          success.clone(),
          |_| Op::Field(source, 1),
          |b| Op::Copy(fallback.resolve(b, error.map(|_| source))),
        ))
      }
      "ok_or" | "ok_or_else" => {
        let hint = context::unique(expected, |ty| ty.outcome()?.error);
        let (fallback, error) = self.fallback(&args[0], name == "ok_or_else", None, hint)?;
        // Some and Ok have the same tag and payload representation.
        Ok(self.select_outcome(
          source,
          Ty::result(success.clone(), error),
          |_| Op::Copy(source),
          |b| {
            let error = fallback.resolve(b, None);
            let tag = b.op(Op::Int(1));
            Op::Pack(vec![tag, error])
          },
        ))
      }
      "ok" | "err" => {
        let tag = self.op(Op::Field(source, 0));
        let (active, elem) = if name == "ok" {
          (self.op(Op::Unary(Unary::Not, tag)), success)
        } else {
          (tag, error.expect("checked Result"))
        };
        self.optional(active, elem.clone(), |b| Ok(b.op(Op::Field(source, 1))))
      }
      "map" | "filter" | "map_err" | "and_then" | "or_else" => {
        self.transform_outcome(name, source, outcome, &args[0], expected)
      }
      _ => unreachable!(),
    }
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
    input: Outcome<'_>,
    arg: &Expr,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let on_error = matches!(name, "map_err" | "or_else");
    let param = if on_error {
      input.error
    } else {
      Some(input.success)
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
      "map" => target.and_then(Ty::outcome).map(|out| out.success.clone()),
      "map_err" => target
        .and_then(Ty::outcome)
        .and_then(|out| out.error.cloned()),
      "filter" => Some(Ty::Bool),
      "or_else" if input.error.is_none() => Some(Ty::option(input.success.clone())),
      _ => target
        .cloned()
        .or_else(|| self.chain_hint(arg, input, on_error)),
    };
    let (function, returned) =
      self.callback(arg, param.map_or(&[][..], std::slice::from_ref), hint)?;
    let ty = match name {
      "map" => input.with_success(returned),
      "map_err" => Ty::result(input.success.clone(), returned),
      "filter" => Ty::option(input.success.clone()),
      _ if compatible(&returned) => returned,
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
      let value = b.invoke_payload(function, param.map(|_| source));
      match name {
        "map" | "map_err" => {
          let tag = b.op(Op::Int(i32::from(on_error)));
          Op::Pack(vec![tag, value])
        }
        "filter" => {
          let result = b.op(Op::Copy(source));
          let missing = b.op(Op::Int(1));
          let clear = Inst::Set(result, Op::Pack(vec![missing]));
          b.emit(Inst::If(value, vec![], vec![clear]));
          Op::Copy(result)
        }
        _ => Op::Copy(value),
      }
    };
    let keep = |_: &mut Self| Op::Copy(source);
    Ok(if on_error {
      self.select_outcome(source, ty, keep, transform)
    } else {
      self.select_outcome(source, ty, transform, keep)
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
    source: Reg,
    ty: Ty,
    success: impl FnOnce(&mut Self) -> Op,
    failure: impl FnOnce(&mut Self) -> Op,
  ) -> Value {
    let tag = self.op(Op::Field(source, 0));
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
