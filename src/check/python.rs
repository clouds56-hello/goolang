//! A Python object is opaque until an explicit conversion. All subexpressions
//! still go through ordinary Goo checking, including the keyword values.

use super::*;
use crate::ir::PythonArg;
use goo_runtime::Kind;

fn argument(ty: &Ty, span: Span) -> Result<()> {
  match ty {
    Ty::Never | Ty::PyObject | Ty::ByteArray | Ty::MemoryView | Ty::Range => Ok(()),
    ty if ty.scalar().is_some() => Ok(()),
    Ty::List(_) | Ty::Dict(..) | Ty::Set(..) | Ty::Tuple(_) => {
      ty.parts().try_for_each(|item| argument(item, span))
    }
    _ => Err(
      span
        .error(format!("cannot pass {ty} directly to Python"))
        .help("Pass a Python object, a primitive value or a collection of supported values."),
    ),
  }
}

impl Builder<'_, '_> {
  pub(super) fn python_value(&mut self, op: PythonOp) -> Value {
    self.value(Ty::PyObject, Op::Python(Box::new(op)))
  }

  pub(super) fn python_convert(&mut self, kind: Kind, reg: Reg) -> Value {
    self.value(
      kind.into(),
      Op::Python(Box::new(PythonOp::Convert(kind, reg))),
    )
  }

  pub(super) fn python_argument(&mut self, expr: &Expr) -> Result<PythonArg> {
    let value = self.expr(expr, None)?;
    argument(&value.ty, expr.span)?;
    Ok(PythonArg {
      reg: value.reg,
      ty: value.ty,
    })
  }

  pub(super) fn python_method(&mut self, base: &Value, call: &calls::Call<'_>) -> Result<Value> {
    let attr = PythonOp::Attribute(base.reg, call.name.value.clone());
    let function = self.python_value(attr);
    self.python_call(
      function,
      None,
      call.args,
      call.labels,
      call.types,
      call.name.span,
    )
  }

  pub(super) fn python_call(
    &mut self,
    function: Value,
    first: Option<Value>,
    positional: &[Expr],
    named: &[(Ident, Expr)],
    types: &[Type],
    span: Span,
  ) -> Result<Value> {
    if !types.is_empty() {
      return Err(span.error("a Python call cannot take Goo type arguments"));
    }
    crate::resolve::unique(named.iter().map(|(name, _)| name), "named argument")?;
    let mut args = Vec::new();
    if let Some(value) = first {
      argument(&value.ty, span)?;
      args.push(PythonArg {
        reg: value.reg,
        ty: value.ty,
      });
    }
    for expr in positional {
      args.push(self.python_argument(expr)?);
    }
    let mut keywords = Vec::new();
    for (name, expr) in named {
      keywords.push(name.value.clone());
      args.push(self.python_argument(expr)?);
    }
    Ok(self.python_value(PythonOp::Call {
      function: function.reg,
      args,
      keywords,
    }))
  }
}
