//! Operator roles have a single, fully determined receiver signature.
//! Supply the second operand's context before evaluating it, and let
//! previews see the same result as the eventual direct call.

use super::*;
use crate::{resolve::MemberAccess, types::substitute};

pub(super) struct OperatorMethod {
  id: usize,
  span: Span,
  types: crate::types::Substitution,
  operand: Ty,
  pub(super) result: Ty,
}

impl Environment<'_> {
  pub(super) fn operator(
    &self,
    receiver: &Ty,
    role: &str,
    span: Span,
  ) -> Result<Option<OperatorMethod>> {
    let (Ty::Struct(owner, args) | Ty::Enum(owner, args)) = receiver else {
      return Ok(None);
    };
    if self.protocol_method(owner, role).is_none() {
      return Ok(None);
    }
    let Some(&[id]) = self.associated(owner, &span.at(role.to_owned()), MemberAccess::Method)?
    else {
      unreachable!("an operator role always names one receiver method")
    };
    let sig = &self.functions[id];
    let bindings = args.iter().cloned().enumerate().collect();
    let concrete = |ty: &Ty| {
      substitute(ty, &bindings, span)?.ok_or_else(|| span.error("unresolved operator type"))
    };
    Ok(Some(OperatorMethod {
      id,
      operand: concrete(&sig.params[1])?,
      result: concrete(&sig.result)?,
      span,
      types: bindings,
    }))
  }
}

impl OperatorMethod {
  pub(super) fn call(
    self,
    builder: &mut Builder<'_, '_>,
    receiver: &Value,
    arg: &Expr,
  ) -> Result<Value> {
    let value = builder.expr(arg, Some(&self.operand))?;
    if value.ty == Ty::Never {
      return Ok(value);
    }
    self.invoke(builder, receiver, &value)
  }

  pub(super) fn invoke(
    self,
    builder: &mut Builder<'_, '_>,
    receiver: &Value,
    arg: &Value,
  ) -> Result<Value> {
    debug_assert_eq!(arg.ty, self.operand);
    if let Some(facts) = &mut builder.generated.inspection {
      facts.target(
        self.span,
        self.id,
        &self.types,
        builder.env,
        builder.generics,
      );
    }
    let mut tables = vec![];
    builder.call_evidence(self.id, &self.types, self.span, &mut tables)?;
    let op = builder.call_with_tables(self.id, &tables, vec![receiver.reg, arg.reg]);
    Ok(builder.value(self.result, op))
  }
}
