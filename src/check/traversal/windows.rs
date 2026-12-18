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

  // This maps an in-bounds index in ascending order. Reversal belongs
  // to the caller, so it also works for range extrema and window starts.
  pub(in crate::check) fn source_index(&mut self, rows: &Rows, index: Reg) -> Reg {
    let index = match rows.stride {
      Some(k) => self.op(Op::Binary(Binary::Mul, index, k)),
      None => index,
    };
    match rows.offset {
      Some(offset) => self.op(Op::Binary(Binary::Add, offset, index)),
      None => index,
    }
  }

  pub(in crate::check) fn sampled_window(
    &mut self,
    mut rows: Rows,
    step: &Expr,
    span: Span,
  ) -> Result<Input> {
    let k = self.expr(step, Some(&Ty::I32))?.reg;
    let zero = self.op(Op::Int(0));
    let invalid = self.op(Op::Binary(Binary::Le, k, zero));
    self.emit(Inst::If(
      invalid,
      vec![Inst::Trap("step_by requires a positive step")],
      vec![],
    ));

    // For a nonempty input, the last retained position is a multiple
    // of k at most length - 1. This avoids adding k to a large length.
    let length = self.op(Op::Int(0));
    let nonempty = self.op(Op::Binary(Binary::Gt, rows.length, zero));
    let offset = rows.reversed().then(|| self.op(Op::Int(0)));
    let (code, ()) = self.scoped(|b| {
      let last = rows.last.unwrap_or_else(|| b.last_index(rows.length));
      let steps = b.op(Op::Binary(Binary::Div, last, k));
      let one = b.op(Op::Int(1));
      b.emit(Inst::Set(length, Op::Binary(Binary::Add, steps, one)));
      if let Some(offset) = offset {
        // Sampling backward may discard a partial step at the low end.
        let remainder = b.op(Op::Binary(Binary::Rem, last, k));
        let first = b.source_index(&rows, remainder);
        b.emit(Inst::Set(offset, Op::Copy(first)));
      }
    });
    self.emit(Inst::If(nonempty, code, vec![]));
    if let Some(offset) = offset {
      rows.offset = Some(offset);
      rows.last = Some(self.last_index(length));
    }
    // With two retained items the product is the distance between
    // two valid source positions. Otherwise the stride is unobservable.
    rows.stride = Some(if let Some(stride) = rows.stride {
      let combined = self.op(Op::Int(1));
      let multiple = self.op(Op::Binary(Binary::Gt, length, combined));
      let scale = Inst::Set(combined, Op::Binary(Binary::Mul, stride, k));
      self.emit(Inst::If(multiple, vec![scale], vec![]));
      combined
    } else {
      k
    });
    rows.length = length;
    TypeSize::default().include(&Ty::list(rows.elem.clone()), span)?;
    Ok(Input::Rows(rows))
  }

  // The second projection starts one logical row later, even on a
  // reversed or sampled input. Each projection gets its own text cursor.
  pub(super) fn adjacent_pairs(&mut self, rows: Rows) -> Rows {
    let start = self.op(Op::Int(0));
    let present = self.op(Op::Binary(Binary::Gt, rows.length, start));
    self.emit(Inst::If(
      present,
      vec![Inst::Set(start, Op::Int(1))],
      vec![],
    ));
    // Both children will only supply indexed rows. A range can keep
    // its original bounds and use the same offset as a list here.
    let second = self.project_window(rows.clone(), Some(start), rows.length, false);
    Rows {
      elem: Ty::Tuple(vec![rows.elem.clone(), rows.elem.clone()]),
      length: second.length,
      offset: None,
      stride: None,
      last: None,
      source: RowSource::Zip(vec![rows, second]),
    }
  }

  pub(in crate::check) fn window(&mut self, rows: Rows, start: Option<Reg>, end: Reg) -> Rows {
    self.project_window(rows, start, end, true)
  }

  fn project_window(
    &mut self,
    mut rows: Rows,
    start: Option<Reg>,
    end: Reg,
    slice_range: bool,
  ) -> Rows {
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
    if rows.stride.is_some() {
      if let Some(lo) = lo {
        // An empty window can begin one past the last sampled row,
        // where projecting into the source could overflow.
        let offset = self.op(Op::Int(0));
        let nonempty = self.op(Op::Binary(Binary::Gt, length, offset));
        let (code, ()) = self.scoped(|b| {
          let first = b.source_index(&rows, lo);
          b.emit(Inst::Set(offset, Op::Copy(first)));
        });
        self.emit(Inst::If(nonempty, code, vec![]));
        rows.offset = Some(offset);
      }
    } else if slice_range && let Some(range) = rows.range() {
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
