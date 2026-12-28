//! Operator roles have a single, fully determined receiver signature.
//! Supply the second operand's context before evaluating it, and let
//! previews see the same result as the eventual direct call.

use super::*;
use crate::{resolve::MemberAccess, types::substitute};

pub(super) struct OperatorMethod {
  id: usize,
  span: Span,
  types: crate::types::Substitution,
  operands: Vec<Ty>,
  pub(super) result: Ty,
}

pub(super) fn tuple_key(axes: &[Axis], span: Span) -> Result<Expr> {
  let items = axes
    .iter()
    .map(|axis| match axis {
      Axis::Key(e) => Ok(e.clone()),
      Axis::Slice(_) => Err(span.error("a protocol subscript accepts keys without slice bounds")),
    })
    .collect::<Result<_>>()?;
  Ok(span.at(ExprKind::Tuple(items)))
}

impl Binary {
  pub(super) fn operator_role(self) -> Option<&'static str> {
    Some(match self {
      Self::Add => "add",
      Self::Sub => "sub",
      Self::Mul => "mul",
      Self::Div => "div",
      Self::Lt => "lt",
      Self::Le => "le",
      Self::Gt => "gt",
      Self::Ge => "ge",
      _ => return None,
    })
  }
}

impl Environment<'_> {
  // Preserve contextual typing for primitive expressions. Any declared
  // operator may instead yield a receiver with its own methods.
  pub(super) fn declared_operator(&self, op: Binary) -> Option<&'static str> {
    op.operator_role()
      .filter(|role| self.protocol_roles.contains(role))
  }

  pub(super) fn property(&self, receiver: &Ty, name: &Ident) -> Result<Option<OperatorMethod>> {
    let (Ty::Struct(owner, args) | Ty::Enum(owner, args)) = receiver else {
      return Ok(None);
    };
    let Some(&[id]) = self.associated(owner, name, MemberAccess::Method)? else {
      return Ok(None);
    };
    if self.functions[id]
      .protocol
      .is_some_and(|role| role.value == "property")
    {
      return self.operator_method(args, id, name.span);
    }
    Ok(None)
  }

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
    self.operator_method(args, id, span)
  }

  fn operator_method(&self, args: &[Ty], id: usize, span: Span) -> Result<Option<OperatorMethod>> {
    let sig = &self.functions[id];
    let bindings = args.iter().cloned().enumerate().collect();
    let concrete = |ty: &Ty| {
      substitute(ty, &bindings, span)?.ok_or_else(|| span.error("unresolved operator type"))
    };
    Ok(Some(OperatorMethod {
      id,
      operands: sig.params[1..]
        .iter()
        .map(concrete)
        .collect::<Result<_>>()?,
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
    let value = builder.expr(arg, Some(&self.operands[0]))?;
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
    debug_assert_eq!(arg.ty, self.operands[0]);
    self.emit(builder, vec![receiver.reg, arg.reg])
  }

  pub(super) fn pair(
    self,
    builder: &mut Builder<'_, '_>,
    receiver: &Value,
    arg: Value,
  ) -> Result<Value> {
    let arg = builder.coerce(arg, Some(&self.operands[0]), self.span)?;
    self.invoke(builder, receiver, &arg)
  }

  pub(super) fn assign(
    self,
    builder: &mut Builder<'_, '_>,
    receiver: &Value,
    index: &Expr,
    rhs: &Expr,
  ) -> Result<bool> {
    let key = builder.expr(index, Some(&self.operands[0]))?;
    if key.ty == Ty::Never {
      return Ok(true);
    }
    let value = builder.expr(rhs, Some(&self.operands[1]))?;
    if value.ty == Ty::Never {
      return Ok(true);
    }
    self.emit(builder, vec![receiver.reg, key.reg, value.reg])?;
    Ok(false)
  }

  pub(super) fn emit(self, builder: &mut Builder<'_, '_>, args: Vec<Reg>) -> Result<Value> {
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
    let op = builder.call_with_tables(self.id, &tables, args);
    Ok(builder.value(self.result, op))
  }
}
