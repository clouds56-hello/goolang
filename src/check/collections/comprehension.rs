//! Each clause is an ordinary loop. The result type is computed once
//! during lowering even when no iteration will reach the output.

use super::*;

impl Builder<'_, '_> {
  pub(in crate::check) fn comprehension(
    &mut self,
    output: &Projection,
    generators: &[Generator],
    expected: Hint<'_>,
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
    expected: Hint<'_>,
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

    self.emit_projection(output, expected, data)
  }

  // Only the innermost clause needs projection temporaries.
  fn emit_projection(&mut self, output: &Projection, expected: Hint<'_>, data: Reg) -> Result<Ty> {
    let (ty, item) = match output {
      Projection::List(expr) => {
        let hint = match expected.known() {
          Some(Ty::List(elem)) => Some(elem.as_ref()),
          _ => None,
        };
        let selected = expected.selected(self, Selector::Index, expr);
        let value = self.project_item(expr, hint, selected)?;
        (Ty::list(value.ty), value.reg)
      }
      Projection::Set(expr) => {
        let (hint, frozen) = match expected.known() {
          Some(Ty::Set(elem, frozen)) => (Some(elem.as_ref()), *frozen),
          _ => (None, false),
        };
        let value = self.project_item(expr, hint, None)?;
        value.ty.collection_key(expr.span, self.generics)?;
        (Ty::set(value.ty, frozen), value.reg)
      }
      Projection::Dict(key, val) => {
        let (k, v) = expected.dictionary();
        let k = self.project_item(key, k, None)?;
        k.ty.collection_key(key.span, self.generics)?;
        let selected = expected.selected(self, Selector::Index, val);
        let v = self.project_item(val, v, selected)?;
        let pair = self.op(Op::Pack(vec![k.reg, v.reg]));
        (Ty::dict(k.ty, v.ty), pair)
      }
    };
    self.emit(Inst::Set(data, Op::GrowList(data, item)));
    Ok(ty)
  }

  fn project_item(
    &mut self,
    expr: &Expr,
    hint: Option<&Ty>,
    selected: Option<Hint<'_>>,
  ) -> Result<Value> {
    let mut value = self.literal_item(expr, Hint::Value(hint), selected)?;
    if value.ty == Ty::Never {
      value.ty = hint
        .or_else(|| selected.and_then(Hint::known))
        .cloned()
        .ok_or_else(|| {
          expr
            .span
            .error("cannot infer a comprehension result from an expression that always exits")
            .help("Annotate the result collection with its element type.")
        })?;
    }
    Ok(value)
  }
}
