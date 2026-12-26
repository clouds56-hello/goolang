//! Build fresh lists and dictionaries directly at a dynamic Python boundary.
//! A stored Goo collection still has a contract, even inside a fresh literal.

use super::*;

#[derive(Clone, Copy)]
pub(in crate::check) enum Literal<'a> {
  Argument,
  Items(&'a Ty),
  Entries(&'a Ty, &'a Ty),
  Keywords,
  // An unannotated Goo input or result snapshots nested Goo dictionaries.
  Boxed,
}

impl<'a> Literal<'a> {
  // A unique collection contract also supplies fields through a nullable
  // annotation. Keep ambiguous shapes on the ordinary evidence path.
  pub(super) fn annotated(expr: &Expr, target: &'a Ty) -> Option<Self> {
    use ExprKind as E;
    if !is_container_literal(expr) {
      return None;
    }
    context::unique(Some(target), |ty| match expr.value {
      E::List(_) | E::Tuple(_) => match ty {
        Ty::PythonList(item) if matches!(expr.value, E::List(_)) => Some(Self::Items(item)),
        Ty::PythonSequence(item) | Ty::PythonIterable(item) => Some(Self::Items(item)),
        _ => None,
      },
      _ => match ty {
        Ty::PythonDict(k, v) | Ty::PythonMapping(k, v) => Some(Self::Entries(k, v)),
        // Iterating a dictionary yields only its keys.
        Ty::PythonIterable(k) => Some(Self::Entries(k, &Ty::PyObject)),
        _ => None,
      },
    })
  }

  fn field(self, column: Column) -> Option<&'a Ty> {
    let ty = match (self, column) {
      (Self::Items(item), _) | (Self::Entries(_, item), Column::Value) => item,
      (Self::Entries(key, _), Column::Key) => key,
      _ => return None,
    };
    (*ty != Ty::PyObject).then_some(ty)
  }
}

pub(in crate::check) fn is_container_literal(expr: &Expr) -> bool {
  match &expr.value {
    ExprKind::Tuple(fields) => !fields.is_empty(), // () is None.
    ExprKind::List(_) | ExprKind::Dict(_) => true,
    _ => calls::empty_braces(expr),
  }
}

impl Builder<'_, '_> {
  pub(in crate::check) fn python_argument_literal(&mut self, expr: &Expr) -> Result<Value> {
    self.expr_at(expr, Hint::PythonLiteral(Literal::Argument), false)
  }

  pub(in crate::check) fn python_literal_item(
    &mut self,
    expr: &Expr,
    mode: Literal<'_>,
    column: Column,
  ) -> Result<PythonArg> {
    let ty = mode.field(column);
    let nested = match ty {
      Some(target) => Literal::annotated(expr, target),
      None if is_container_literal(expr) => Some(match mode {
        Literal::Boxed => Literal::Boxed,
        _ => Literal::Argument,
      }),
      _ => None,
    };
    if let Some(nested) = nested {
      let value = self.expr_at(expr, Hint::PythonLiteral(nested), false)?;
      return self.host_argument(value, expr.span);
    }
    let input = ty.cloned().map(Input::Python);
    let value = self.python_actual(expr, input.as_ref(), |e| e)?;
    // Ordinary Python arguments already copy mutable Goo fields. An
    // omitted slot additionally snapshots any nested Goo dictionaries.
    if matches!(mode, Literal::Boxed)
      && matches!(
        value.ty,
        Ty::List(_) | Ty::Dict(..) | Ty::Tuple(_) | Ty::Union(_)
      )
    {
      let boxed = self.python_value(PythonOp::BoxValue {
        value,
        snapshot_dictionaries: true,
      });
      return Ok(PythonArg {
        reg: boxed.reg,
        ty: boxed.ty,
      });
    }
    Ok(value)
  }

  pub(in crate::check) fn python_literal(
    &mut self,
    expr: &Expr,
    mode: Literal<'_>,
  ) -> Result<Value> {
    use ExprKind as E;
    let mut exits = false;
    let result = match &expr.value {
      E::Tuple(_) => return self.tuple(expr, Hint::PythonLiteral(mode)),
      E::List(items) => {
        let list = self.python_value(PythonOp::Positional);
        for item in items {
          let value = self.python_literal_item(item, mode, Column::Value)?;
          exits |= value.ty == Ty::Never;
          if !exits {
            self.op(Op::Python(Box::new(PythonOp::PushArgument {
              list: list.reg,
              value,
              expand: false,
            })));
          }
        }
        list
      }
      E::Block(_) if calls::empty_braces(expr) => self.python_value(PythonOp::Keywords),
      E::Dict(items) => {
        let dict = self.python_value(PythonOp::Keywords);
        for (key, item) in items {
          let at = key.span;
          let key = self.python_literal_item(key, mode, Column::Key)?;
          if matches!(mode, Literal::Keywords)
            && !matches!(key.ty, Ty::Str | Ty::Never)
            && !key.ty.is_python()
          {
            return Err(at.error("`**` requires a Python object or a dictionary with string keys"));
          }
          let value = self.python_literal_item(item, mode, Column::Value)?;
          // Continue checking later fields after a return, as for Goo literals.
          exits |= key.ty == Ty::Never || value.ty == Ty::Never;
          if !exits {
            self.op(Op::Python(Box::new(PythonOp::SetItem(
              dict.reg, key, value,
            ))));
          }
        }
        dict
      }
      _ => unreachable!(),
    };
    Ok(if exits { Value::never() } else { result })
  }
}
