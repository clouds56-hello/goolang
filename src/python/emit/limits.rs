//! Reject excessive expansion before native CPython instructions try
//! to allocate the result. Mirror the shared scalar evaluator's bounds.

use super::*;

const MAX_BYTES: i64 = goo_runtime::MAX_SCALAR_BYTES as i64;
const MAX_BITS: i64 = 8 * MAX_BYTES;

impl Builder {
  pub(super) fn check_result(&mut self, primitive: Primitive, dest: Reg) {
    use goo_runtime::Operation::*;
    match primitive.op {
      Ord if primitive.lhs == Kind::Str => self.reject_surrogate(dest),
      Upper | Lower if primitive.lhs == Kind::Bytes => {
        self.global("$len", true);
        self.load(dest);
        self.asm.op(Call, 1);
        self.at_most(MAX_BYTES);
      }
      Repr | Upper | Lower => self.check_text_length(dest),
      ToI32 => {
        for (limit, compare) in [(i32::MIN, LT), (i32::MAX, GT)] {
          self.load(dest);
          self.int(i64::from(limit));
          self.asm.op(CompareOp, compare);
          let valid = self.asm.label();
          self.asm.jump(PopJumpIfFalse, valid);
          self.raise("$OverflowError", "integer outside the i32 range");
          self.asm.mark(valid);
        }
      }
      _ if primitive.result() == Some(Kind::Int) => self.check_magnitude(dest),
      _ => {}
    }
  }

  // Consume the size at the top of the stack.
  fn at_most(&mut self, maximum: i64) {
    self.int(maximum);
    self.asm.op(CompareOp, GT);
    let valid = self.asm.label();
    self.asm.jump(PopJumpIfFalse, valid);
    self.raise("$OverflowError", "scalar value exceeds the resource limit");
    self.asm.mark(valid);
  }

  fn check_sign(&mut self, count: Reg, message: &str) {
    self.load(count);
    self.int(0);
    self.asm.op(CompareOp, LT);
    let valid = self.asm.label();
    self.asm.jump(PopJumpIfFalse, valid);
    self.raise("$ValueError", message);
    self.asm.mark(valid);
  }

  // Native ord and chr allow isolated surrogates. Goolang strings must
  // round-trip through UTF-8, including values supplied by a Python host.
  pub(super) fn reject_surrogate(&mut self, code: Reg) {
    let valid = self.asm.label();
    for (bound, compare) in [(0xd800, GE), (0xdfff, LE)] {
      self.load(code);
      self.int(bound);
      self.asm.op(CompareOp, compare);
      self.asm.jump(PopJumpIfFalse, valid);
    }
    self.raise("$ValueError", "expected a Unicode scalar value");
    self.asm.mark(valid);
  }

  fn bits(&mut self, n: Reg) {
    self.callable(|f| {
      f.load(n);
      f.attr("bit_length");
    });
    self.asm.op(Call, 0);
  }

  pub(super) fn check_magnitude(&mut self, n: Reg) {
    self.bits(n);
    self.at_most(MAX_BITS);
  }

  pub(super) fn utf8_size(&mut self, text: Reg) {
    self.global("$len", true);
    self.callable(|f| {
      f.load(text);
      f.attr("encode");
    });
    self.asm.op(Call, 0);
    self.asm.op(Call, 1);
  }

  pub(super) fn check_text_length(&mut self, text: Reg) {
    self.utf8_size(text);
    self.at_most(MAX_BYTES);
  }

  pub(super) fn check_byte_count(&mut self, count: Reg) {
    self.load(count);
    self.at_most(MAX_BYTES);
  }

  pub(super) fn check_product(&mut self, a: Reg, b: Reg) {
    // The product of two nonzero integers has at least m+n-1 bits.
    self.bits(a);
    self.bits(b);
    self.asm.op(BinaryOp, ADD);
    self.at_most(MAX_BITS + 1);
  }

  pub(super) fn check_power(&mut self, a: Reg, b: Reg) {
    self.check_sign(b, "negative integer exponent");
    // A base with m bits has magnitude at least 2 ** (m-1).
    self.bits(a);
    self.int(1);
    self.asm.op(BinaryOp, SUB);
    self.load(b);
    self.asm.op(BinaryOp, MUL);
    self.at_most(MAX_BITS - 1);
  }

  pub(super) fn shift_left(&mut self, value: Reg, amount: Reg) {
    self.check_sign(amount, "negative shift count");
    let zero = self.asm.label();
    let done = self.asm.label();
    self.load(value);
    self.asm.op(ToBool, 0);
    self.asm.jump(PopJumpIfFalse, zero);
    self.bits(value);
    self.load(amount);
    self.asm.op(BinaryOp, ADD);
    self.at_most(MAX_BITS);
    self.pair(value, amount);
    self.asm.op(BinaryOp, SHL);
    self.asm.jump(JumpForward, done);
    self.asm.mark(zero);
    self.int(0);
    self.asm.mark(done);
  }

  pub(super) fn repeat(&mut self, p: Primitive, a: Reg, b: Reg) {
    let (source, count) = if p.lhs.integer() { (b, a) } else { (a, b) };
    let text = p.result() == Some(Kind::Str);
    let empty = self.asm.label();
    let done = self.asm.label();
    // Skip index conversion altogether for huge counts with an empty
    // result. CPython would first try to narrow them to a machine word.
    self.load(count);
    self.int(0);
    self.asm.op(CompareOp, GT);
    self.asm.jump(PopJumpIfFalse, empty);
    self.load(source);
    self.asm.op(ToBool, 0);
    self.asm.jump(PopJumpIfFalse, empty);
    if text {
      self.utf8_size(source);
    } else {
      self.global("$len", true);
      self.load(source);
      self.asm.op(Call, 1);
    }
    self.load(count);
    self.asm.op(BinaryOp, MUL);
    self.at_most(MAX_BYTES);
    self.pair(source, count);
    self.asm.op(BinaryOp, MUL);
    self.asm.jump(JumpForward, done);
    self.asm.mark(empty);
    if text {
      self.text("");
    } else {
      self.literal(Literal::Bytes(vec![]));
    }
    self.asm.mark(done);
  }
}
