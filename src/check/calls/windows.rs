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
    let window = if take {
      self.window(rows, None, limit)
    } else {
      self.window(rows, Some(limit), length)
    };
    TypeSize::default().include(&Ty::list(window.elem.clone()), span)?;
    Ok(Input::Rows(window))
  }
}
