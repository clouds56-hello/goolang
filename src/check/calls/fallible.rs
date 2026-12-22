//! One traversal per operation. A Result error keeps its tag. Nullable
//! failures use the absence tag of the output type.

use super::*;
use crate::check::traversal::Rows;

impl Builder<'_, '_> {
  pub(super) fn try_collect_rows(
    &mut self,
    rows: Rows,
    convert: Option<&Expr>,
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
    let (function, item) = if let Some(convert) = convert {
      let hint = context::collected_item(expected);
      let (function, output) = self.callback(convert, std::slice::from_ref(&rows.elem), hint)?;
      (Some(function), output)
    } else {
      (None, rows.elem.clone())
    };
    let Some(outcome) = item.outcome() else {
      return Err(match convert {
        Some(expr) => expr.span.error(format!(
          "`try_map` needs a callback returning Option or Result, found {item}"
        )),
        None => span.error(format!(
          "`try_collect` needs Option or Result items, found {item}"
        )),
      });
    };
    let ty = outcome.with_success(Ty::list(outcome.success.clone()));
    // Reserving the entire input length would defeat early stopping on a
    // large range. Grow a private prefix only after each success.
    let zero = self.op(Op::Int(0));
    let values = self.op(Op::ListWithCapacity(zero));
    let tag = self.op(Op::Copy(zero));
    let result = self.value(ty, Op::Unit);
    let end = rows.length;
    self.for_window(rows, None, end, |b, row, _| {
      let item = row.register(b);
      let value = match function {
        Some(f) => b.op(Op::Invoke(f, vec![item])),
        None => item,
      };
      let failed = b.failure_test(value, &outcome);
      let failure = if outcome.error.is_some() {
        Op::Copy(value)
      } else {
        b.option_none(&Ty::list(outcome.success.clone()))
      };
      b.emit(Inst::Set(tag, Op::Copy(failed)));
      b.emit(Inst::If(
        tag,
        vec![Inst::Set(result.reg, failure), Inst::Break],
        vec![],
      ));
      let payload = b.success_payload(value, &outcome);
      b.emit(Inst::Set(values, Op::GrowList(values, payload)));
    });
    self.emit(Inst::If(
      tag,
      vec![],
      vec![Inst::Set(result.reg, Op::Pack(vec![tag, values]))],
    ));
    Ok(result)
  }

  pub(super) fn try_fold_rows(
    &mut self,
    rows: Rows,
    start: &Expr,
    step: &Expr,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let target = context::unique(expected, |ty| ty.outcome().map(|_| ty));
    let seed_hint = target
      .and_then(Ty::outcome)
      .map(|out| out.success)
      .or_else(|| self.reducer_input(step, 0));
    let seed = self.expr(start, seed_hint.as_ref())?;
    let hint = target
      .cloned()
      .or_else(|| self.reducer_hint(step, &seed.ty, &rows.elem));
    let (function, output) = self.callback(step, &[seed.ty.clone(), rows.elem.clone()], hint)?;
    if output.outcome().is_none_or(|out| out.success != seed.ty) {
      return Err(step.span.error(format!(
        "`try_fold` needs a step returning Option<{}> or Result<{}, _>, found {output}",
        seed.ty, seed.ty
      )));
    }
    // Keep the wrapped accumulator. Empty folds return the original seed
    // and every nonempty fold reuses the last result of its step.
    let nullable = output.result_parts().is_none();
    let initial = if nullable {
      self.option_some(seed.reg, &seed.ty)
    } else {
      Op::Pack(vec![self.op(Op::Int(0)), seed.reg])
    };
    let state = self.value(output, initial);
    let end = rows.length;
    self.for_window(rows, None, end, |b, row, _| {
      let item = row.register(b);
      let acc = if nullable {
        b.option_payload(state.reg, &seed.ty)
      } else {
        b.op(Op::Field(state.reg, 1))
      };
      b.emit(Inst::Set(state.reg, Op::Invoke(function, vec![acc, item])));
      let failed = if nullable {
        b.option_missing(state.reg, &seed.ty)
      } else {
        b.op(Op::Field(state.reg, 0))
      };
      b.emit(Inst::If(failed, vec![Inst::Break], vec![]));
    });
    Ok(state)
  }
}
