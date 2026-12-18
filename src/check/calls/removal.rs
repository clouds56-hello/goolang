//! Remove the first equal item. A missing item keeps the entire
//! sequence, including its order, in a fresh outer collection.

use super::*;
use goo_runtime::{Text, TextMethod, TextPattern};
use traversal::Rows;

const TOO_LONG: &str = "sequence after removal exceeds the size limit";

impl Argument<'_> {
  fn probe(self, b: &mut Builder<'_, '_>, elem: &Ty) -> Result<Value> {
    let expr = self.expr;
    match self.emit(b) {
      Some(value) => Ok(value),
      None => b.equality_operand(expr, elem),
    }
  }
}

impl Builder<'_, '_> {
  // A match can shorten the input by one. A longer input cannot
  // fit even on a hit. At the boundary a missing item must fail.
  fn removal_limit(&mut self, len: Reg, max: i32) -> (Reg, Reg) {
    let max_input = self.op(Op::Int(max + 1));
    let too_long = self.op(Op::Binary(Binary::Gt, len, max_input));
    self.emit(Inst::If(too_long, vec![Inst::Trap(TOO_LONG)], vec![]));
    let limit = self.op(Op::Int(max));
    let must_match = self.op(Op::Binary(Binary::Gt, len, limit));
    (limit, must_match)
  }

  pub(super) fn remove_item(
    &mut self,
    source: Value,
    item: Argument<'_>,
    span: Span,
  ) -> Result<Value> {
    let expr = item.expr;
    let zero = self.op(Op::Int(0));
    let (op, pos, empty, must_match) = match &source.ty {
      Ty::List(elem) => {
        let key = item.probe(self, elem)?;
        if key.ty == Ty::Never {
          return Ok(source);
        }
        let rows = self.prepare_rows(Input::Value(source.clone()), span)?;
        let end = rows.length;
        let (_, required) = self.removal_limit(end, list_ops::MAX_LIST_EXPANSION);
        let at = self.scan_equal(rows, key, None, end, true, expr.span)?;
        (
          Sequence::SpliceList,
          at,
          Op::ListWithCapacity(zero),
          required,
        )
      }
      Ty::ByteArray => {
        let key = self.byte_operand(expr)?;
        if key.ty == Ty::Never {
          return Ok(source);
        }
        let len = self.op(Op::Length(source.reg));
        let (_, required) = self.removal_limit(len, goo_runtime::MAX_SCALAR_BYTES as i32);
        let mut find = Text::new(TextMethod::Find, false);
        find.pattern = TextPattern::I32;
        let at = self.op(Op::Text(find, vec![source.reg, key.reg]));
        (
          Sequence::SpliceBytes,
          at,
          Op::Scalar(Constant::Bytes(vec![])),
          required,
        )
      }
      _ => return Err(span.error(format!("cannot call `remove` on {}", source.ty))),
    };

    // Both searches return -1 on a miss. Then the end is already 0.
    // Replacing [0, 0) with an empty sequence makes a shallow copy.
    let one = self.op(Op::Int(1));
    let end = self.op(Op::Binary(Binary::Add, pos, one));
    let absent = self.op(Op::Binary(Binary::Lt, pos, zero));
    self.emit(Inst::If(
      absent,
      vec![
        Inst::If(must_match, vec![Inst::Trap(TOO_LONG)], vec![]),
        Inst::Set(pos, Op::Copy(zero)),
      ],
      vec![],
    ));
    let empty = self.op(empty);
    Ok(self.value(
      source.ty,
      Op::Sequence(op, vec![source.reg, pos, end, empty]),
    ))
  }

  // A direct traversal can exceed the size of a materialized list.
  // Leave room for one skipped item and check the actual result.
  pub(super) fn remove_row(&mut self, rows: Rows, item: Argument<'_>) -> Result<Value> {
    let span = item.expr.span;
    let key = item.probe(self, &rows.elem)?;
    let ty = Ty::list(rows.elem.clone());
    if key.ty == Ty::Never {
      let zero = self.op(Op::Int(0));
      return Ok(self.value(ty, Op::ListWithCapacity(zero)));
    }
    let (limit, full) = self.removal_limit(rows.length, list_ops::MAX_LIST_EXPANSION);
    let cap = self.op(Op::Copy(rows.length));
    self.emit(Inst::If(
      full,
      vec![Inst::Set(cap, Op::Copy(limit))],
      vec![],
    ));
    let result = self.value(ty, Op::ListWithCapacity(cap));
    let removed = self.op(Op::Bool(false));
    let len = rows.length;
    self.for_window(rows, None, len, |b, row, next| -> Result<()> {
      let value = row.into_value(b);
      let (search, ()) = b.region(|b| {
        let equal = b.binary(Binary::Eq, value.clone(), key, span)?;
        b.emit(Inst::If(
          equal.reg,
          vec![Inst::Set(removed, Op::Bool(true)), Inst::Continue],
          vec![],
        ));
        let excess = b.op(Op::Binary(Binary::Gt, next, limit));
        b.emit(Inst::If(excess, vec![Inst::Trap(TOO_LONG)], vec![]));
        Ok(())
      })?;
      b.emit(Inst::If(removed, vec![], search));
      b.emit(Inst::Push(result.reg, value.reg));
      Ok(())
    })?;
    Ok(result)
  }
}
