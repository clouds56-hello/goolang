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
      Self::Function(f) => {
        let args = error.into_iter().map(|r| b.op(Op::Field(r, 1))).collect();
        b.op(Op::Invoke(f, args))
      }
    }
  }
}

impl Builder<'_, '_> {
  pub(in crate::check) fn outcome_arity(name: &str) -> Option<usize> {
    match name {
      "is_some" | "is_none" | "is_ok" | "is_err" | "ok" | "err" => Some(1),
      "unwrap_or" | "unwrap_or_else" | "ok_or" | "ok_or_else" => Some(2),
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
    let outcome = ty.outcome().zip(source);
    let valid = match name {
      "is_some" | "is_none" | "ok_or" | "ok_or_else" => outcome
        .filter(|(out, _)| out.error.is_none())
        .ok_or_else(|| invalid("Option")),
      "is_ok" | "is_err" | "ok" | "err" => outcome
        .filter(|(out, _)| out.error.is_some())
        .ok_or_else(|| invalid("Result")),
      _ => outcome.ok_or_else(|| invalid("Option or Result")),
    };
    let (Outcome { success, error }, source) = valid?;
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
      _ => unreachable!(),
    }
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
