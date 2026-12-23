//! Result is a tagged enum in every value position. Only the paths that
//! actually supply a function result can introduce a success implicitly.

use super::*;

mod inference;
pub(crate) use inference::infer_signatures;
pub(super) use inference::{Inferred, Probe};

// A capture followed immediately by ! reaches the failure continuation
// with the original exception in hand. It needs neither a pair nor a test.
enum Failure<'a> {
  Test(Reg, &'a str),
  Caught(Reg),
}

fn forwards_result(expr: &Expr) -> bool {
  use ExprKind as E;
  match &expr.value {
    E::If(_, _, Some(_)) | E::Match(..) | E::Loop(..) => true,
    E::Block(block) => block.tail.is_some() || !block.stmts.is_empty(),
    _ => false,
  }
}

fn fits(from: &Ty, to: &Ty) -> bool {
  from == to
    || from.widens_exception_to(to)
    || matches!(to, Ty::Union(members) if crate::types::fits_union(from, members))
}

pub(super) fn can_return_error(
  env: &Environment<'_>,
  expr: &Expr,
  ty: &Ty,
  hint: Hint<'_>,
) -> bool {
  if ty.result_parts().is_none() {
    return false;
  }
  if let Hint::Returning(target) = hint
    && let Some((success, _)) = target.result_parts()
    && fits(ty, success)
  {
    return false;
  }
  // A qualified function such as Maker::Ok() can return an Err.
  !matches!(expr.value.call_site().map(|call| &call.callee.value),
    Some(ExprKind::Variant(path, name)) if name.value == "Ok"
      && env.lookup_type(&path.name).and_then(Ty::result_parts).is_some())
}

impl Builder<'_, '_> {
  pub(super) fn return_hint<'t>(&self, expr: &Expr, target: &'t Ty) -> Hint<'t> {
    use ExprKind as E;
    let (success, error) = target.result_parts().unwrap();
    if forwards_result(expr) {
      return Hint::Returning(target);
    }
    if matches!(expr.value, E::Catch(..)) {
      // A boundary always produces its own Result. Preserve an explicitly
      // nested success when the caller wants to store the captured value.
      if success.result_parts().is_some()
        && related::Preview::new(self).receiver(expr).as_ref() == Some(success)
      {
        return Hint::Value(Some(success));
      }
      return Hint::Value(Some(target));
    }
    // Constructors can need both parameters even when their single
    // argument is an empty literal. A call that already returns Result
    // can similarly need context for its generic parameters or callback.
    if let Some(call) = expr.value.call_site() {
      if let E::Variant(path, _) = &call.callee.value
        && self
          .env
          .lookup_type(&path.name)
          .is_some_and(|ty| ty.result_parts().is_some())
      {
        return Hint::Value(Some(target));
      }
      if let Some(ty) = related::Preview::new(self).receiver(expr)
        && let Some((ok, err)) = ty.result_parts()
        && ty != *success
      {
        // The call may forward an existing Result through a generic
        // parameter. Inferring that parameter from a wider return type
        // would require widening a Result in argument position.
        if ty != *target && fits(ok, success) && fits(err, error) {
          return Hint::Value(None);
        }
        return Hint::Value(Some(target));
      }
    }
    Hint::Value(Some(success))
  }

  pub(super) fn finish_value(&mut self, value: Value, hint: Hint<'_>, span: Span) -> Result<Value> {
    if matches!(hint, Hint::With) {
      if matches!(value.ty, Ty::Never | Ty::NoneType) {
        return Ok(value);
      }
      self.forward_result(&value, span)?;
      return Ok(self.unit());
    }
    if matches!(hint, Hint::InferReturn) {
      self.inferred.as_mut().unwrap().observe(value.ty, span)?;
      // Each return has already supplied its own evidence. Do not
      // constrain the next branch to this one's unwrapped success.
      return Ok(Value::never());
    }
    let Hint::Returning(target) = hint else {
      return self.coerce(value, hint.known(), span);
    };
    if value.ty == *target || value.ty == Ty::Never {
      return Ok(value);
    }
    let (success, error) = target.result_parts().unwrap();
    if let Some((ok, err)) = value.ty.result_parts()
      && value.ty != *success
      && !matches!(success, Ty::Union(members) if members.contains(&value.ty))
    {
      // Widen only the active field. A narrower error union can have
      // different tag numbers even though the outer Err tag is stable.
      let tag = self.op(Op::Field(value.reg, 0));
      let payload = self.op(Op::Field(value.reg, 1));
      let dest = self.new_reg();
      let mut arm = |from: &Ty, to: &Ty| {
        self
          .region(|b| {
            let item = Value {
              reg: payload,
              ty: from.clone(),
            };
            let item = b.coerce(item, Some(to), span)?;
            b.emit(Inst::Set(dest, Op::Pack(vec![tag, item.reg])));
            Ok(())
          })
          .map(|(code, ())| code)
      };
      let yes = arm(err, error)?;
      let no = arm(ok, success)?;
      self.emit(Inst::If(tag, yes, no));
      return Ok(Value {
        reg: dest,
        ty: target.clone(),
      });
    }
    let payload = self.coerce(value, Some(success), span)?;
    let tag = self.op(Op::Int(0));
    Ok(self.value(target.clone(), Op::Pack(vec![tag, payload.reg])))
  }

  pub(super) fn propagate(
    &mut self,
    inner: &Expr,
    label: Option<&str>,
    span: Span,
  ) -> Result<Value> {
    if let ExprKind::Catch(operand, filter) = &inner.value {
      return self.catch_expression(operand, filter.as_deref(), None, Some((inner, span)));
    }
    let input = self.expr(inner, None)?;
    if input.ty == Ty::Never {
      return Ok(input);
    }
    let Some(source) = input.ty.outcome() else {
      return Err(
        span
          .error(format!("cannot propagate {} with `!`", input.ty))
          .help("Use `!` on a nullable value or a Result."),
      );
    };
    let name = match (&inner.value, label) {
      (_, Some(text)) => text,
      (ExprKind::Var(id), _) if id.value.len() <= MAX_PROPAGATION_LABEL_BYTES => &id.value,
      _ => "value",
    };
    self.forward_failure(&input.ty, &source, Failure::Test(input.reg, name), span)?;
    if input.ty == Ty::NoneType {
      return Ok(Value::never());
    }
    Ok(Value {
      reg: if self.inferred.is_some() {
        input.reg
      } else {
        self.success_payload(input.reg, &source)
      },
      ty: source.success,
    })
  }

  /// Propagating the outcome of a statement never reads the Ok payload.
  pub(super) fn forward_result(&mut self, value: &Value, span: Span) -> Result<()> {
    if let Some(source) = value.ty.outcome()
      && source.error.is_some()
    {
      self.forward_failure(&value.ty, &source, Failure::Test(value.reg, ""), span)?;
    }
    Ok(())
  }

  pub(super) fn forward_caught(&mut self, ty: &Ty, payload: Reg, span: Span) -> Result<()> {
    self.forward_failure(ty, &ty.outcome().unwrap(), Failure::Caught(payload), span)
  }

  fn forward_failure(
    &mut self,
    input: &Ty,
    source: &crate::types::Outcome<'_>,
    mode: Failure<'_>,
    span: Span,
  ) -> Result<()> {
    if let Some(handler) = &mut self.handler {
      handler.propagates = true;
    }
    if let Some(inferred) = &mut self.inferred {
      inferred.propagates = true;
      inferred.failure(source.error.cloned().unwrap_or_else(Ty::none_error));
      return Ok(());
    }
    let Some(ret) = self.ret.clone() else {
      return Err(
        span
          .error("`!` requires a known Option or Result return type")
          .help("Declare the lambda result, for example `(x: i32?) -> i32? { x! + 1 }`."),
      );
    };
    let local = self.handler.is_some();
    let mismatch = || {
      if local && let Some((_, error)) = ret.result_parts() {
        return span.error(format!(
          "cannot propagate {input} to context manager `exit` expecting Result<(), {error}>"
        ));
      }
      span.error(format!(
        "cannot propagate {input} from a function returning {ret}"
      ))
    };
    // The singleton can be tested and always propagates as an operand.
    // A procedure has no distinct success path for its caller to test.
    let Some(target) = ret.outcome().filter(|_| ret != Ty::NoneType) else {
      return Err(mismatch());
    };
    let (failure, ()) = self.region(|b| {
      let reg = match (source.error, target.error) {
        (None, None) => {
          let absent = b.option_none(&target.success);
          b.op(absent)
        }
        (Some(_), None) => return Err(mismatch().help(
          "Return a compatible Result, or explicitly discard the error with `.ok()!`."
        )),
        (Some(from), Some(to)) if from == to && let Failure::Test(reg, _) = mode => reg,
        (from, Some(to)) => {
          let value = match (&mode, from) {
            (Failure::Caught(reg), Some(ty)) => Value { reg: *reg, ty: ty.clone() },
            (Failure::Test(reg, _), Some(ty)) => b.value(ty.clone(), Op::Field(*reg, 1)),
            (Failure::Test(_, name), None) => {
              let message = b.op(Op::Str(format!("{name} is None")));
              b.value(Ty::none_error(), Op::Pack(vec![message]))
            }
            (Failure::Caught(_), None) => unreachable!(),
          };
          let error = b.coerce(value, Some(to), span).map_err(|err| {
            if from.is_none() {
              mismatch().help(format!(
                "NoneError does not fit {to}. Include NoneError in the error type or choose an error with `.ok_or(error)!`."
              ))
            } else {
              mismatch().help(err.message)
            }
          })?;
          b.fail_payload(error.reg, &ret);
          return Ok(());
        }
      };
      b.fail(reg);
      Ok(())
    })?;
    if let Failure::Test(reg, _) = mode
      && *input != Ty::NoneType
    {
      let failed = self.failure_test(reg, source);
      self.emit(Inst::If(failed, failure, vec![]));
    } else {
      self.code.extend(failure);
    }
    Ok(())
  }
}
