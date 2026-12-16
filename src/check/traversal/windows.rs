//! A traversal window restricts the source indices without changing the
//! numbering of its rows. The caller checks the bounds before projecting.

use super::*;

impl Builder<'_, '_> {
  pub(in crate::check) fn last_index(&mut self, length: Reg) -> Reg {
    let one = self.op(Op::Int(1));
    self.op(Op::Binary(Binary::Sub, length, one))
  }

  pub(super) fn add_offsets(&mut self, a: Option<Reg>, b: Option<Reg>) -> Option<Reg> {
    match (a, b) {
      (Some(a), Some(b)) => Some(self.op(Op::Binary(Binary::Add, a, b))),
      _ => a.or(b),
    }
  }

  pub(in crate::check) fn window(&mut self, mut rows: Rows, start: Option<Reg>, end: Reg) -> Rows {
    if start.is_none() && end == rows.length {
      return rows;
    }
    let length = match start {
      None => end,
      Some(start) => self.op(Op::Binary(Binary::Sub, end, start)),
    };
    // A reversed [a..b] selects the original [length-b..length-a].
    // Future reversals flip only the selected interval.
    let (lo, hi) = if rows.reversed() {
      let lo = (end != rows.length).then(|| self.op(Op::Binary(Binary::Sub, rows.length, end)));
      let hi = match start {
        None => rows.length,
        Some(start) => self.op(Op::Binary(Binary::Sub, rows.length, start)),
      };
      rows.last = Some(self.last_index(length));
      (lo, hi)
    } else {
      (start, end)
    };
    if let Some(range) = rows.range() {
      // Keeping a compact progression lets sum, extrema and truth queries
      // continue to use their constant-work implementations.
      let range = self.range_slice(range, rows.length, lo, hi);
      rows.source = RowSource::Sequence {
        seq: range,
        full_length: length,
        cursor: None,
      };
    } else {
      rows.offset = self.add_offsets(rows.offset, lo);
    }
    rows.length = length;
    rows
  }

  // A range's mathematical next step may overshoot both the exclusive
  // stop and i32. Use the actual stop for a boundary at the end.
  pub(in crate::check) fn range_slice(
    &mut self,
    range: &Value,
    length: Reg,
    start: Option<Reg>,
    end: Reg,
  ) -> Value {
    if start.is_none() && end == length {
      return range.clone();
    }
    let result = self.value(Ty::Range, Op::Copy(range.reg));
    let zero = self.op(Op::Int(0));
    let nonempty = self.op(Op::Binary(Binary::Gt, length, zero));
    let (code, ()) = self.scoped(|b| {
      let stop = b.op(Op::Sequence(Sequence::Stop, vec![range.reg]));
      let begin = match start {
        None => b.op(Op::Sequence(Sequence::Start, vec![range.reg])),
        Some(i) => b.range_boundary(range.reg, length, i, stop),
      };
      let end = b.range_boundary(range.reg, length, end, stop);
      let step = b.op(Op::Sequence(Sequence::Step, vec![range.reg]));
      b.emit(Inst::Set(
        result.reg,
        Op::Sequence(Sequence::Range, vec![begin, end, step]),
      ));
    });
    // Every valid slice of an empty range preserves its original fields.
    self.emit(Inst::If(nonempty, code, vec![]));
    result
  }

  fn range_boundary(&mut self, range: Reg, length: Reg, index: Reg, stop: Reg) -> Reg {
    if index == length {
      return stop;
    }
    let value = self.op(Op::Copy(stop));
    let inside = self.op(Op::Binary(Binary::Lt, index, length));
    let read = Op::Sequence(Sequence::RangeIndex, vec![range, index]);
    self.emit(Inst::If(inside, vec![Inst::Set(value, read)], vec![]));
    value
  }
}
