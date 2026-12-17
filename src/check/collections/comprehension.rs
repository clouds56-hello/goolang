//! Each clause is an ordinary loop. The result type is computed once
//! during lowering even when no iteration will reach the output.

use super::*;

impl Builder<'_, '_> {
  pub(in crate::check) fn comprehension(
    &mut self,
    output: &Projection,
    generators: &[Generator],
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
    let zero = self.op(Op::Int(0));
    let data = self.op(Op::ListWithCapacity(zero));
    let ty = self.generate(output, generators, expected, data)?;
    if matches!(ty, Ty::List(_)) {
      Ok(Value { ty, reg: data })
    } else {
      self.collect_table(ty, data, span)
    }
  }

  fn generate(
    &mut self,
    output: &Projection,
    generators: &[Generator],
    expected: Option<&Ty>,
    data: Reg,
  ) -> Result<Ty> {
    if let Some((generator, rest)) = generators.split_first() {
      return self.for_binding(&generator.iteration, |b| {
        for guard in &generator.guards {
          b.guard_test(guard, Inst::Continue)?;
        }
        b.generate(output, rest, expected, data)
      });
    }

    let (ty, item) = match output {
      Projection::List(expr) => {
        let hint = match expected {
          Some(Ty::List(elem)) => Some(elem.as_ref()),
          _ => None,
        };
        let value = self.project_item(expr, hint)?;
        (Ty::list(value.ty), value.reg)
      }
      Projection::Set(expr) => {
        let (hint, frozen) = match expected {
          Some(Ty::Set(elem, frozen)) => (Some(elem.as_ref()), *frozen),
          _ => (None, false),
        };
        let value = self.project_item(expr, hint)?;
        value.ty.key_kind(expr.span)?;
        (Ty::set(value.ty, frozen), value.reg)
      }
      Projection::Dict(key, val) => {
        let (k, v) = match expected {
          Some(Ty::Dict(k, v)) => (Some(k.as_ref()), Some(v.as_ref())),
          _ => (None, None),
        };
        let k = self.project_item(key, k)?;
        k.ty.key_kind(key.span)?;
        let v = self.project_item(val, v)?;
        let pair = self.op(Op::Pack(vec![k.reg, v.reg]));
        (Ty::dict(k.ty, v.ty), pair)
      }
    };
    self.emit(Inst::Set(data, Op::GrowList(data, item)));
    Ok(ty)
  }

  fn project_item(&mut self, expr: &Expr, hint: Option<&Ty>) -> Result<Value> {
    let mut value = self.expr(expr, hint)?;
    if value.ty == Ty::Never {
      value.ty = hint.cloned().ok_or_else(|| {
        expr
          .span
          .error("cannot infer a comprehension result from an expression that always exits")
          .help("Annotate the result collection with its element type.")
      })?;
    }
    Ok(value)
  }
}
