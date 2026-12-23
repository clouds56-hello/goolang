//! An exception boundary protects the evaluation of the entire operand.
//! The surrounding return, loop and checked failure targets stay active.

use super::*;

impl Builder<'_, '_> {
  // A union of exceptions shares the same payload representation. Reading
  // a common property needs only the exception, never its union tag.
  pub(super) fn widen_exception(&mut self, value: &Value, target: &Ty) -> Value {
    debug_assert!(value.ty.widens_exception_to(target));
    if matches!(value.ty, Ty::Union(_)) {
      self.value(target.clone(), Op::Field(value.reg, 1))
    } else {
      Value {
        ty: target.clone(),
        reg: value.reg,
      }
    }
  }

  pub(super) fn exception_filter(&self, filter: Option<&Type>) -> Result<Ty> {
    let Some(filter) = filter else {
      return Ok(Ty::EXCEPTION);
    };
    let ty = self.ty(filter)?;
    let kinds = ty.exception_kinds();
    if kinds.is_empty() {
      return Err(
        filter
          .span
          .error(format!("expected an exception type or union, found {ty}")),
      );
    }
    for (i, kind) in kinds.iter().enumerate() {
      for other in &kinds[..i] {
        if kind.accepts(*other) || other.accepts(*kind) {
          return Err(
            filter
              .span
              .error(format!(
                "overlapping exception filters `{}` and `{}`",
                other.name(),
                kind.name()
              ))
              .help("Use the wider type to capture both."),
          );
        }
      }
    }
    Ok(ty)
  }

  pub(super) fn catch_expression(
    &mut self,
    inner: &Expr,
    filter: Option<&Type>,
    expected: Option<&Ty>,
    propagate: Option<(&Expr, Span)>,
  ) -> Result<Value> {
    let filter = self.exception_filter(filter)?;
    let hint = context::unique(expected, |ty| Some(ty.result_parts()?.0));
    let dest = self.new_reg();
    let error = self.new_reg();
    let (body, success) = self.region(|b| {
      let value = b.expr(inner, hint)?;
      if value.ty == Ty::Never {
        return Ok(if propagate.is_some() {
          Ty::Never
        } else {
          hint.cloned().unwrap_or(Ty::NoneType)
        });
      }
      let op = if propagate.is_some() {
        Op::Copy(value.reg)
      } else {
        Op::MakeResult {
          failed: false,
          payload: value.reg,
        }
      };
      b.emit(Inst::Set(dest, op));
      Ok(value.ty)
    })?;
    let ty = Ty::result(success.clone(), filter.clone());
    let (handler, ()) = self.region(|b| {
      b.resume_after_exception();
      let payload = b.exception_payload(error, &filter);
      if let Some((expr, span)) = propagate {
        if let Some(facts) = &mut b.generated.inspection {
          facts.typed(expr, &ty, b.generics);
        }
        b.forward_caught(&ty, payload, span)?;
      } else {
        b.emit(Inst::Set(
          dest,
          Op::MakeResult {
            failed: true,
            payload,
          },
        ));
      }
      Ok(())
    })?;
    self.emit(Inst::Catch {
      filter,
      body,
      error,
      handler,
    });
    Ok(Value {
      reg: dest,
      ty: if propagate.is_some() { success } else { ty },
    })
  }

  // The backend matched a class before entering the handler. For a
  // union, select a tag in canonical order and retain the original object.
  pub(super) fn exception_payload(&mut self, error: Reg, filter: &Ty) -> Reg {
    let Ty::Union(members) = filter else {
      return error;
    };
    let tag = self.op(Op::Int(0));
    for (i, member) in members.iter().enumerate().skip(1) {
      let Ty::Exception(kind) = member else {
        unreachable!()
      };
      let test = self.op(Op::ExceptionIs(error, *kind));
      self.emit(Inst::If(
        test,
        vec![Inst::Set(tag, Op::Int(i as i32))],
        vec![],
      ));
    }
    self.op(Op::Pack(vec![tag, error]))
  }
}
