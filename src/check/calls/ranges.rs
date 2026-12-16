//! Constant-work reductions on compact ranges. A user predicate, floating
//! point addition or complex addition still requires ordered traversal.

use super::*;

impl Builder<'_, '_> {
  pub(super) fn range_truth(&mut self, seq: &Value, len: Reg, all: bool) -> Value {
    let zero = self.op(Op::Int(0));
    let has_zero = self.op(Op::Sequence(Sequence::RangeContains, vec![seq.reg, zero]));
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

  pub(super) fn fixed_range_sum(&mut self, seq: &Value, len: Reg, seed: Value) -> Value {
    let start = self.op(Op::Sequence(Sequence::Start, vec![seq.reg]));
    let step = self.op(Op::Sequence(Sequence::Step, vec![seq.reg]));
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
    len: Reg,
    reversed: bool,
    seed: Value,
    span: Span,
  ) -> Result<Value> {
    let zero = self.op(Op::Int(0));
    let nonempty = self.op(Op::Binary(Binary::Gt, len, zero));
    let (sum, ()) = self.region(|b| {
      let one = b.op(Op::Int(1));
      let last = b.op(Op::Binary(Binary::Sub, len, one));
      let start = b.element(seq, Ty::I32, zero).reg;
      let end = b.element(seq, Ty::I32, last).reg;
      let (first, last) = if reversed { (end, start) } else { (start, end) };
      let value = b.derived_call(
        generated::Derived::RangeSum,
        Ty::Int,
        vec![seed.reg, len, first, last],
        span,
      );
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
    let mut param = |ty| Value {
      ty,
      reg: self.new_reg(),
    };
    let seed = param(Ty::Int);
    let len = param(Ty::I32);
    let first = param(Ty::I32);
    let last = param(Ty::I32);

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
