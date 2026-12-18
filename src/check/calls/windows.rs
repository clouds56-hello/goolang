//! Select one optional endpoint or retain an interval for a later consumer.

use super::*;
use crate::check::traversal::Rows;

impl Builder<'_, '_> {
  pub(super) fn endpoint(&mut self, rows: Rows, last: bool) -> Result<Value> {
    let zero = self.op(Op::Int(0));
    let nonempty = self.op(Op::Binary(Binary::Gt, rows.length, zero));
    self.optional(nonempty, rows.elem.clone(), |b| {
      let index = if last {
        b.last_index(rows.length)
      } else {
        zero
      };
      Ok(b.read_row(rows, index).register(b))
    })
  }

  pub(super) fn counted_window(
    &mut self,
    rows: Rows,
    count: &Expr,
    take: bool,
    span: Span,
  ) -> Result<Input> {
    let length = rows.length;
    let count = self.expr(count, Some(&Ty::I32))?;
    let zero = self.op(Op::Int(0));
    let negative = self.op(Op::Binary(Binary::Lt, count.reg, zero));
    self.emit(Inst::If(
      negative,
      vec![Inst::Trap("negative item count")],
      vec![],
    ));
    // The count may be a parameter used again later. Clamp a copy.
    let limit = self.op(Op::Copy(count.reg));
    let too_large = self.op(Op::Binary(Binary::Gt, limit, length));
    self.emit(Inst::If(
      too_large,
      vec![Inst::Set(limit, Op::Copy(length))],
      vec![],
    ));
    self.select_window(rows, limit, take, span)
  }

  pub(super) fn predicate_window(
    &mut self,
    rows: Rows,
    predicate: &Expr,
    take: bool,
    span: Span,
  ) -> Result<Input> {
    let (test, _) = self.callback(predicate, std::slice::from_ref(&rows.elem), Some(Ty::Bool))?;
    // With no failing row the whole input is the matching prefix.
    // Probe a copy of the traversal so the selected window starts with
    // its own cursors, even after a partial UTF-8 scan.
    let limit = self.op(Op::Copy(rows.length));
    let one = self.op(Op::Int(1));
    self.for_window(rows.clone(), None, rows.length, |b, row, next| {
      let item = row.register(b);
      let keep = b.op(Op::Invoke(test, vec![item]));
      b.emit(Inst::If(
        keep,
        vec![],
        vec![
          Inst::Set(limit, Op::Binary(Binary::Sub, next, one)),
          Inst::Break,
        ],
      ));
    });
    self.select_window(rows, limit, take, span)
  }

  fn select_window(&mut self, rows: Rows, limit: Reg, take: bool, span: Span) -> Result<Input> {
    let window = if take {
      self.window(rows, None, limit)
    } else {
      let end = rows.length;
      self.window(rows, Some(limit), end)
    };
    TypeSize::default().include(&Ty::list(window.elem.clone()), span)?;
    Ok(Input::Rows(window))
  }
}
