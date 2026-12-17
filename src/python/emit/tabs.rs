//! Native expandtabs allocates its entire result. Verify the encoded
//! length first, with one shared helper per input family in each module.

use super::*;

const TEXT: &str = "$check_text_tabs";
const BINARY: &str = "$check_binary_tabs";
const MAX_BYTES: i64 = goo_runtime::MAX_SCALAR_BYTES as i64;
const DATA: Reg = 0;
const WIDTH: Reg = 1;
const SIZE: Reg = 2;
const COUNT: Reg = 3;
const START: Reg = 4;
const TAB: Reg = 5;
const LAST: Reg = 6;

impl Builder {
  pub(super) fn check_tabs(&mut self, source: Reg, width: Reg, unicode: bool) {
    self.global(if unicode { TEXT } else { BINARY }, true);
    self.pair(source, width);
    self.asm.op(Call, 2);
    self.asm.op(PopTop, 0);
  }

  pub(in crate::python) fn link_tab_checks(&mut self, caller: &Self) -> Result<()> {
    for (name, unicode) in [(TEXT, true), (BINARY, false)] {
      if caller.names.contains_key(name) && !self.names.contains_key(name) {
        let mut check = Self::new(self.asm.version, name, 2, 7, false);
        check.tab_size_check(unicode);
        self.define(name, check.finish()?);
      }
    }
    Ok(())
  }

  fn tab_size_check(&mut self, unicode: bool) {
    let method = |f: &mut Builder, name: &str, pattern: &str| {
      f.callable(|b| {
        b.load(DATA);
        b.attr(name);
      });
      if unicode {
        f.text(pattern);
      } else {
        f.literal(Literal::Bytes(pattern.as_bytes().to_vec()));
      }
    };
    let done = self.asm.label();
    if unicode {
      self.utf8_size(DATA);
    } else {
      self.global("$len", true);
      self.load(DATA);
      self.asm.op(Call, 1);
    }
    self.asm.op(StoreFast, SIZE);
    method(self, "count", "\t");
    self.asm.op(Call, 1);
    self.asm.op(StoreFast, COUNT);

    // Nonpositive tab sizes remove precisely one byte per tab.
    let positive = self.asm.label();
    self.load(WIDTH);
    self.int(0);
    self.asm.op(CompareOp, LE);
    self.asm.jump(PopJumpIfFalse, positive);
    self.pair(SIZE, COUNT);
    self.asm.op(BinaryOp, SUB);
    self.at_most(MAX_BYTES);
    self.asm.jump(JumpForward, done);
    self.asm.mark(positive);

    // One through WIDTH spaces replace each tab. If the upper bound
    // fits, Python's native implementation can proceed immediately.
    self.load(SIZE);
    self.at_most(MAX_BYTES);
    self.pair(SIZE, COUNT);
    self.load(WIDTH);
    self.int(1);
    self.asm.op(BinaryOp, SUB);
    self.asm.op(BinaryOp, MUL);
    self.asm.op(BinaryOp, ADD);
    self.int(MAX_BYTES);
    self.asm.op(CompareOp, GT);
    self.asm.jump(PopJumpIfFalse, done);

    // Locate tabs and the last CR or LF between successive tabs. The
    // ranges searched in successive iterations are disjoint.
    self.int(0);
    self.asm.op(StoreFast, START);
    let head = self.asm.label();
    self.asm.mark(head);
    method(self, "find", "\t");
    self.load(START);
    self.asm.op(Call, 2);
    self.asm.op(StoreFast, TAB);
    self.load(TAB);
    self.int(0);
    self.asm.op(CompareOp, GE);
    self.asm.jump(PopJumpIfFalse, done);
    for separator in ["\r", "\n"] {
      let next = self.asm.label();
      method(self, "rfind", separator);
      self.pair(START, TAB);
      self.asm.op(Call, 3);
      self.asm.op(StoreFast, LAST);
      self.load(LAST);
      self.int(0);
      self.asm.op(CompareOp, GE);
      self.asm.jump(PopJumpIfFalse, next);
      self.load(LAST);
      self.int(1);
      self.asm.op(BinaryOp, ADD);
      self.asm.op(StoreFast, START);
      self.asm.mark(next);
    }

    // Add WIDTH - 1 - ((TAB - START) % WIDTH) bytes.
    self.pair(SIZE, WIDTH);
    self.int(1);
    self.asm.op(BinaryOp, SUB);
    self.pair(TAB, START);
    self.asm.op(BinaryOp, SUB);
    self.load(WIDTH);
    self.asm.op(BinaryOp, REM);
    self.asm.op(BinaryOp, SUB);
    self.asm.op(BinaryOp, ADD);
    self.asm.op(StoreFast, SIZE);
    self.load(SIZE);
    self.at_most(MAX_BYTES);
    self.load(TAB);
    self.int(1);
    self.asm.op(BinaryOp, ADD);
    self.asm.op(StoreFast, START);
    self.asm.jump(JumpBackward, head);

    self.asm.mark(done);
    self.literal(Literal::None);
    self.asm.op(ReturnValue, 0);
  }
}
