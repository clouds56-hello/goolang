//! Reject excessive expansion before native CPython instructions try
//! to allocate the result. Mirror the shared scalar evaluator's bounds.

use super::*;
use goo_runtime::FieldFormat;

const MAX_BYTES: i64 = goo_runtime::MAX_SCALAR_BYTES as i64;
const MAX_BITS: i64 = 8 * MAX_BYTES;
const TEXT_LINES: &str = "$check_text_lines";
const BINARY_LINES: &str = "$check_binary_lines";

impl Builder {
  pub(super) fn check_result(&mut self, primitive: Primitive, dest: Reg) {
    use goo_runtime::Operation::*;
    match primitive.op {
      Ord if primitive.lhs == Kind::Str => self.reject_surrogate(dest),
      op if op.case_name().is_some() && primitive.lhs == Kind::Bytes => {
        self.check_byte_length(dest);
      }
      op if op == Repr || op.case_name().is_some() => self.check_text_length(dest),
      ToI32 => self.check_i32(dest),
      _ if primitive.result() == Some(Kind::Int) => self.check_magnitude(dest),
      _ => {}
    }
  }

  pub(super) fn check_i32(&mut self, value: Reg) {
    for (limit, compare) in [(i32::MIN, LT), (i32::MAX, GT)] {
      self.load(value);
      self.int(i64::from(limit));
      self.asm.op(CompareOp, compare);
      let valid = self.asm.label();
      self.asm.jump(PopJumpIfFalse, valid);
      self.raise("$OverflowError", "integer outside the i32 range");
      self.asm.mark(valid);
    }
  }

  pub(super) fn check_divmod(&mut self, op: goo_runtime::Divmod, dest: Reg) {
    if op.component() != Kind::Int {
      return;
    }
    // The quotient fits the dividend's magnitude. The remainder
    // fits the divisor's. Only host integers may exceed our limit.
    for (index, input) in [(0, op.lhs), (1, op.rhs)] {
      if input == Kind::Int {
        self.callable(|f| {
          f.field(dest, index);
          f.attr("bit_length");
        });
        self.asm.op(Call, 0);
        self.at_most(MAX_BITS);
      }
    }
  }

  // Consume the size at the top of the stack.
  pub(super) fn at_most(&mut self, maximum: i64) {
    self.int(maximum);
    self.asm.op(CompareOp, GT);
    let valid = self.asm.label();
    self.asm.jump(PopJumpIfFalse, valid);
    self.raise("$OverflowError", "scalar value exceeds the resource limit");
    self.asm.mark(valid);
  }

  pub(super) fn check_padding(&mut self, args: &[Reg], unicode: bool) {
    let (data, width) = (args[0], args[1]);
    if !unicode {
      self.check_byte_length(data);
      self.load(width);
      self.at_most(MAX_BYTES);
      return;
    }
    self.check_padded_text(
      data,
      |b| b.load(width),
      |b| {
        if let Some(&fill) = args.get(2) {
          b.utf8_size(fill);
          b.asm.op(BinaryOp, MUL);
        }
      },
    );
  }

  fn check_padded_text(
    &mut self,
    data: Reg,
    width: impl Fn(&mut Self),
    scale: impl FnOnce(&mut Self),
  ) {
    let length = |b: &mut Self| {
      b.global("$len", true);
      b.load(data);
      b.asm.op(Call, 1);
    };
    // The native width counts scalars. Add only the missing units,
    // multiplied by the encoded length of the chosen fill.
    self.utf8_size(data);
    let ready = self.asm.label();
    width(self);
    length(self);
    self.asm.op(CompareOp, GT);
    self.asm.jump(PopJumpIfFalse, ready);
    width(self);
    length(self);
    self.asm.op(BinaryOp, SUB);
    scale(self);
    self.asm.op(BinaryOp, ADD);
    self.asm.mark(ready);
    self.at_most(MAX_BYTES);
  }

  fn native_format(&mut self, format: FieldFormat, value: Reg) {
    self.callable(|f| {
      f.load(value);
      f.attr("__format__");
    });
    self.text(&format.python_spec());
    self.asm.op(Call, 1);
  }

  pub(super) fn format_field(&mut self, format: FieldFormat, value: Reg, dest: Reg) {
    if format.style == 'c' {
      self.reject_surrogate(value);
    }
    if let Some(limit) = format.integer_bit_limit(false) {
      let negative = format.integer_bit_limit(true).unwrap();
      if format.kind == Kind::Int || limit < 32 || negative < 32 {
        self.bits(value);
        if limit != negative {
          self.load(value);
          self.int(0);
          self.asm.op(CompareOp, LT);
          self.int(limit - negative);
          self.asm.op(BinaryOp, MUL);
          self.asm.op(BinaryOp, ADD);
        }
        self.at_most(limit);
      }
    }
    if let Some((preview, extra)) = format.precision_probe() {
      self.global("$len", true);
      self.native_format(preview, value);
      self.asm.op(Call, 1);
      if format.kind == Kind::Complex {
        // Each visible finite component contributes exactly one run
        // of extra zeroes. Divide the preview length by its precision
        // to count those runs. Signs, grouping, parentheses and both
        // whole parts together use fewer than 1,075 other characters.
        self.asm.op(StoreFast, dest);
        self.load(dest);
        self.load(dest);
        self.int(i64::from(preview.precision.unwrap()));
        self.asm.op(BinaryOp, FLOOR_DIV);
        self.int(i64::from(extra));
        self.asm.op(BinaryOp, MUL);
        self.asm.op(BinaryOp, ADD);
        self.at_most(MAX_BYTES);
      } else {
        // Nonfinite reals also fit with the unused zeroes reserved.
        self.at_most(MAX_BYTES - i64::from(extra));
      }
    }
    // Only a width over a quarter of the byte budget can overflow
    // through padding. Measure the unpadded value before requesting
    // such a field, using the same checked input register both times.
    if i64::from(format.width) > MAX_BYTES / 4
      && (matches!(format.style, 's' | 'c') || !format.fill.is_ascii())
    {
      let mut plain = format;
      plain.width = 0;
      self.native_format(plain, value);
      self.asm.op(StoreFast, dest);
      self.check_padded_text(
        dest,
        |b| b.int(i64::from(format.width)),
        |b| {
          b.int(format.fill.len_utf8() as i64);
          b.asm.op(BinaryOp, MUL);
        },
      );
    }
    self.native_format(format, value);
  }

  // Native splitlines has no cut limit. Each line consumes at least
  // one element, so only large inputs need a count before allocation.
  pub(super) fn check_line_count(&mut self, source: Reg, unicode: bool) {
    let cap = goo_runtime::MAX_SPLIT_PARTS as i64;
    let valid = self.asm.label();
    self.global("$len", true);
    self.load(source);
    self.asm.op(Call, 1);
    self.int(cap);
    self.asm.op(CompareOp, GT);
    self.asm.jump(PopJumpIfFalse, valid);

    self.global(if unicode { TEXT_LINES } else { BINARY_LINES }, true);
    self.load(source);
    self.asm.op(Call, 1);
    self.asm.op(PopTop, 0);
    self.asm.mark(valid);
  }

  pub(in crate::python) fn link_line_checks(&mut self, caller: &Self) -> Result<()> {
    for (name, unicode) in [(TEXT_LINES, true), (BINARY_LINES, false)] {
      if caller.names.contains_key(name) && !self.names.contains_key(name) {
        let mut check = Self::new(self.asm.version, name, 1, 1, false);
        check.check_large_lines(unicode);
        self.define(name, check.finish()?);
      }
    }
    Ok(())
  }

  fn check_large_lines(&mut self, unicode: bool) {
    // A nonempty input has one line plus the number of separators.
    // Count CRLF just once and omit the line after a final separator.
    let breaks = goo_runtime::line_breaks(unicode);
    let pattern = |b: &mut Builder, s: &str| {
      if unicode {
        b.text(s);
      } else {
        b.literal(Literal::Bytes(s.as_bytes().to_vec()));
      }
    };
    self.int(1);
    for ending in breaks.iter().map(char::to_string).chain(["\r\n".into()]) {
      self.callable(|b| {
        b.load(0);
        b.attr("count");
      });
      pattern(self, &ending);
      self.asm.op(Call, 1);
      self
        .asm
        .op(BinaryOp, if ending == "\r\n" { SUB } else { ADD });
    }
    self.callable(|b| {
      b.load(0);
      b.attr("endswith");
    });
    for c in breaks {
      pattern(self, &c.to_string());
    }
    self.asm.op(BuildTuple, breaks.len() as u32);
    self.asm.op(Call, 1);
    self.asm.op(BinaryOp, SUB);
    self.int(goo_runtime::MAX_SPLIT_PARTS as i64);
    self.asm.op(CompareOp, GT);
    let valid = self.asm.label();
    self.asm.jump(PopJumpIfFalse, valid);
    self.raise("$AssertionError", "split exceeds the field limit");
    self.asm.mark(valid);
    self.literal(Literal::None);
    self.asm.op(ReturnValue, 0);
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

  // Reserve two characters for the prefix. A minus sign takes up
  // one more digit's worth of bits. No string is allocated yet.
  pub(super) fn check_radix_length(&mut self, n: Reg, width: u32) {
    self.bits(n);
    self.load(n);
    self.int(0);
    self.asm.op(CompareOp, LT);
    self.int(i64::from(width));
    self.asm.op(BinaryOp, MUL);
    self.asm.op(BinaryOp, ADD);
    self.at_most((MAX_BYTES - 2) * i64::from(width));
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

  pub(super) fn check_byte_length(&mut self, data: Reg) {
    self.global("$len", true);
    self.load(data);
    self.asm.op(Call, 1);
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

  pub(super) fn round_integer(&mut self, value: Reg, digits: Reg) {
    // The native integer implementation can build 10 ** -digits. When
    // that unit is more than twice the magnitude we know the answer.
    let native = self.asm.label();
    let done = self.asm.label();
    self.load(digits);
    self.bits(value);
    self.int(3);
    self.asm.op(BinaryOp, FLOOR_DIV);
    self.asm.op(UnaryNegative, 0);
    self.asm.op(CompareOp, LT);
    self.asm.jump(PopJumpIfFalse, native);
    self.int(0);
    self.asm.jump(JumpForward, done);
    self.asm.mark(native);
    self.global("$round", true);
    self.pair(value, digits);
    self.asm.op(Call, 2);
    self.asm.mark(done);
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
