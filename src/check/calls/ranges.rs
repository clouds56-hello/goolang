//! Constant-work reductions on compact ranges. A user predicate, floating
//! point addition or complex addition still requires ordered traversal.

use super::*;
use crate::check::traversal::Rows;

impl Builder<'_, '_> {
  // Both endpoints are in original source order. Only the exact sum
  // with a seed needs to distinguish the direction of iteration.
  pub(super) fn range_bounds(&mut self, seq: &Value, rows: &Rows, zero: Reg) -> (Reg, Reg) {
    let last = self.last_index(rows.length);
    let end = self.source_index(rows, last);
    let first = self.element(seq, Ty::I32, rows.offset.unwrap_or(zero));
    let last = self.element(seq, Ty::I32, end);
    (first.reg, last.reg)
  }

  pub(super) fn range_truth(&mut self, seq: &Value, rows: &Rows, all: bool) -> Value {
    let len = rows.length;
    let zero = self.op(Op::Int(0));
    let has_zero = self.op(Op::Sequence(Sequence::RangeContains, vec![seq.reg, zero]));
    if let Some(stride) = rows.stride {
      // Check the position of zero in the original range. Its presence
      // proves start / step is exact and its negation fits i32. Computing
      // the sampled step in value space could exceed i32 even for two rows.
      let (check, ()) = self.scoped(|b| {
        let start = b.op(Op::Sequence(Sequence::Start, vec![seq.reg]));
        let step = b.op(Op::Sequence(Sequence::Step, vec![seq.reg]));
        let quotient = b.op(Op::Binary(Binary::Div, start, step));
        let index = b.op(Op::Binary(Binary::Sub, zero, quotient));
        let delta = match rows.offset {
          Some(offset) => b.op(Op::Binary(Binary::Sub, index, offset)),
          None => index,
        };
        let pos = b.op(Op::Binary(Binary::Div, delta, stride));
        let remainder = b.op(Op::Binary(Binary::Rem, delta, stride));
        let aligned = b.op(Op::Binary(Binary::Eq, remainder, zero));
        let after = b.op(Op::Binary(Binary::Ge, delta, zero));
        let before = b.op(Op::Binary(Binary::Lt, pos, len));
        let within = b.op(Op::Binary(Binary::BitAnd, after, before));
        b.emit(Inst::Set(
          has_zero,
          Op::Binary(Binary::BitAnd, within, aligned),
        ));
      });
      self.emit(Inst::If(has_zero, check, vec![]));
    }
    let no_zero = self.value(Ty::Bool, Op::Unary(Unary::Not, has_zero));
    if all {
      return no_zero;
    }
    // The step is nonzero. At most one element can be false.
    let one = self.op(Op::Int(1));
    let multiple = self.op(Op::Binary(Binary::Gt, len, one));
    let nonempty = self.op(Op::Binary(Binary::Gt, len, zero));
    let truthy = self.op(Op::Binary(Binary::BitOr, multiple, no_zero.reg));
    self.value(Ty::Bool, Op::Binary(Binary::BitAnd, nonempty, truthy))
  }

  pub(super) fn fixed_range_sum(&mut self, seq: &Value, rows: &Rows, seed: Value) -> Value {
    let len = rows.length;
    let start = self.op(Op::Sequence(Sequence::Start, vec![seq.reg]));
    let step = self.op(Op::Sequence(Sequence::Step, vec![seq.reg]));
    // Wrapping the selected start and step is exact modulo 2^32.
    let start = match rows.offset {
      Some(offset) => {
        let skip = self.op(Op::Binary(Binary::Mul, step, offset));
        self.op(Op::Binary(Binary::Add, start, skip))
      }
      None => start,
    };
    let step = match rows.stride {
      Some(k) => self.op(Op::Binary(Binary::Mul, step, k)),
      None => step,
    };
    // n * start + n * (n - 1) / 2 * step, modulo 2^32. Divide the
    // even factor first. The odd factor is n for odd n, otherwise n - 1.
    let one = self.op(Op::Int(1));
    let half = self.op(Op::Binary(Binary::Shr, len, one));
    let prev = self.op(Op::Binary(Binary::Sub, len, one));
    let odd = self.op(Op::Binary(Binary::BitOr, prev, one));
    let pairs = self.op(Op::Binary(Binary::Mul, half, odd));
    let base = self.op(Op::Binary(Binary::Mul, len, start));
    let change = self.op(Op::Binary(Binary::Mul, pairs, step));
    let total = self.op(Op::Binary(Binary::Add, base, change));
    self.value(Ty::I32, Op::Binary(Binary::Add, seed.reg, total))
  }

  pub(super) fn wide_range_sum(
    &mut self,
    seq: &Value,
    rows: &Rows,
    seed: Value,
    span: Span,
  ) -> Result<Value> {
    let len = rows.length;
    let zero = self.op(Op::Int(0));
    let nonempty = self.op(Op::Binary(Binary::Gt, len, zero));
    let (sum, ()) = self.region(|b| {
      let (start, end) = b.range_bounds(seq, rows, zero);
      let (first, last) = if rows.reversed() {
        (end, start)
      } else {
        (start, end)
      };
      let value = b.derived_call(
        generated::Derived::RangeSum,
        Ty::Int,
        vec![seed.reg, len, first, last],
        span,
      )?;
      b.emit(Inst::Set(seed.reg, Op::Copy(value.reg)));
      Ok(())
    })?;
    self.emit(Inst::If(nonempty, sum, vec![]));
    Ok(seed)
  }

  // The helper receives a nonempty range in traversal order. For an
  // arbitrary precision seed, check the scalar size limit at both extrema
  // of the running total. Its only possible interior turn is at zero.
  pub(in crate::check) fn wide_range_sum_body(&mut self, span: Span) -> Result<()> {
    let seed = Value {
      ty: Ty::Int,
      reg: 1,
    };
    let len = Value {
      ty: Ty::I32,
      reg: 2,
    };
    let first = Value {
      ty: Ty::I32,
      reg: 3,
    };
    let last = Value {
      ty: Ty::I32,
      reg: 4,
    };

    let zero = self.op(Op::Int(0));
    let start_negative = self.op(Op::Binary(Binary::Lt, first.reg, zero));
    let end_negative = self.op(Op::Binary(Binary::Lt, last.reg, zero));
    let crosses = self.op(Op::Binary(Binary::Ne, start_negative, end_negative));
    let first = self.primitive(Operation::ToInt, first, None, span)?;
    let (check, ()) = self.region(|b| {
      // Opposite signs imply at least two terms. With d = -step,
      // floor(first / d) is the index just before or exactly on zero.
      let one = b.value(Ty::I32, Op::Int(1));
      let change = b.binary(Binary::Sub, first.clone(), last.clone(), span)?;
      let steps = b.binary(Binary::Sub, len.clone(), one.clone(), span)?;
      let d = b.primitive(Operation::FloorDiv, change, Some(steps), span)?;
      let index = b.primitive(Operation::FloorDiv, first.clone(), Some(d.clone()), span)?;
      let distance = b.binary(Binary::Mul, index.clone(), d, span)?;
      let end = b.binary(Binary::Sub, first.clone(), distance, span)?;
      let count = b.binary(Binary::Add, index, one, span)?;
      b.partial_sum(seed.clone(), first.clone(), end, count, span)?;
      Ok(())
    })?;
    self.emit(Inst::If(crosses, check, vec![]));
    let total = self.partial_sum(seed, first, last, len, span)?;
    self.emit(Inst::Return(total.reg));
    Ok(())
  }

  fn partial_sum(
    &mut self,
    seed: Value,
    first: Value,
    last: Value,
    len: Value,
    span: Span,
  ) -> Result<Value> {
    let pair = self.binary(Binary::Add, first, last, span)?;
    let twice = self.binary(Binary::Mul, pair, len, span)?;
    let two = self.value(Ty::I32, Op::Int(2));
    let sum = self.primitive(Operation::FloorDiv, twice, Some(two), span)?;
    self.binary(Binary::Add, seed, sum, span)
  }
}
