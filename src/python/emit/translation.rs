//! Use CPython's native translation after checking the size in UTF-8.
//! The table constructor converts the native ordinals and None values
//! to Goolang's uniform dictionary of replacement strings.

use super::*;

const NORMALIZE: &str = "$translation_strings";
const CHECK: &str = "$check_translation";
const MAX_BYTES: i64 = goo_runtime::MAX_SCALAR_BYTES as i64;

const TABLE: Reg = 0;
const SOURCE: Reg = 1;
const INDEX: Reg = 2;
const LENGTH: Reg = 3;
const ITEM: Reg = 4;
const VALUE: Reg = 5;
const SIZE: Reg = 6;
const KEYS: Reg = 7;
const SCALAR: Reg = 8;
const HITS: Reg = 9;

impl Builder {
  pub(super) fn make_translation(&mut self, unicode: bool, args: &[Reg]) {
    let table = Ty::dict(Ty::I32, Ty::Str);
    let shared = unicode && self.dictionaries.contains(&table);
    if shared {
      self.global(&dictionaries::class_name(&table), true);
    }
    if unicode {
      self.global(NORMALIZE, true);
    }
    self.callable(|f| {
      f.global(if unicode { "$str" } else { "$bytes" }, false);
      f.attr("maketrans");
    });
    for &arg in args {
      self.load(arg);
    }
    self.asm.op(Call, args.len() as u32);
    if unicode {
      self.asm.op(Call, 1);
    }
    if shared {
      self.asm.op(Call, 1);
    }
  }

  pub(super) fn check_translation(&mut self, source: Reg, table: Reg) {
    self.global(CHECK, true);
    self.pair(table, source);
    self.asm.op(Call, 2);
    self.asm.op(PopTop, 0);
  }

  pub(in crate::python) fn link_translations(&mut self, caller: &Self) -> Result<()> {
    if caller.names.contains_key(NORMALIZE) && !self.names.contains_key(NORMALIZE) {
      let mut f = Self::new(self.asm.version, NORMALIZE, 1, 6, false);
      f.normalize_table();
      self.define(NORMALIZE, f.finish()?);
    }
    if caller.names.contains_key(CHECK) && !self.names.contains_key(CHECK) {
      let mut f = Self::new(self.asm.version, CHECK, 2, 10, false);
      f.translation_limit();
      self.define(CHECK, f.finish()?);
    }
    Ok(())
  }

  fn translation_items(&mut self, data: Reg, body: impl FnOnce(&mut Self)) {
    self.global("$len", true);
    self.load(data);
    self.asm.op(Call, 1);
    self.asm.op(StoreFast, LENGTH);
    self.int(0);
    self.asm.op(StoreFast, INDEX);
    let head = self.asm.label();
    let done = self.asm.label();
    self.asm.mark(head);
    self.pair(INDEX, LENGTH);
    self.asm.op(CompareOp, LT);
    self.asm.jump(PopJumpIfFalse, done);
    self.pair(data, INDEX);
    self.asm.op(BinarySubscript, 0);
    self.asm.op(StoreFast, ITEM);
    body(self);
    self.load(INDEX);
    self.int(1);
    self.asm.op(BinaryOp, ADD);
    self.asm.op(StoreFast, INDEX);
    self.asm.jump(JumpBackward, head);
    self.asm.mark(done);
  }

  fn translation_keys(&mut self, dest: Reg) {
    self.global("$list", true);
    self.load(TABLE);
    self.asm.op(Call, 1);
    self.asm.op(StoreFast, dest);
  }

  fn normalize_table(&mut self) {
    self.translation_keys(SOURCE);
    self.translation_items(SOURCE, |f| {
      f.reject_surrogate(ITEM);
      let ordinary = f.asm.label();
      let write = f.asm.label();
      f.pair(TABLE, ITEM);
      f.asm.op(BinarySubscript, 0);
      f.asm.op(StoreFast, VALUE);
      f.load(VALUE);
      f.literal(Literal::None);
      f.asm.op(IsOp, 0);
      f.asm.jump(PopJumpIfFalse, ordinary);
      f.text("");
      f.asm.jump(JumpForward, write);
      f.asm.mark(ordinary);
      f.reject_surrogate(VALUE);
      f.global("$chr", true);
      f.load(VALUE);
      f.asm.op(Call, 1);
      f.asm.mark(write);
      f.asm.op(StoreFast, VALUE);
      f.callable(|b| {
        b.load(TABLE);
        b.attr("__setitem__");
      });
      f.pair(ITEM, VALUE);
      f.asm.op(Call, 2);
      f.asm.op(PopTop, 0);
    });
    self.load(TABLE);
    self.asm.op(ReturnValue, 0);
  }

  // A replacement used at least once cannot exceed the entire result.
  // Check its character count before encoding a potentially large host value.
  fn check_replacement(&mut self) {
    self.global("$len", true);
    self.load(VALUE);
    self.asm.op(Call, 1);
    self.at_most(MAX_BYTES);
  }

  fn translation_limit(&mut self) {
    // A few native counts avoid a bytecode iteration per scalar for
    // large inputs with a small set of changes. For a larger table
    // visit the source once, independent of the number of keys.
    let scan = self.asm.label();
    let done = self.asm.label();
    self.global("$len", true);
    self.load(TABLE);
    self.asm.op(Call, 1);
    self.int(8);
    self.asm.op(CompareOp, LE);
    self.asm.jump(PopJumpIfFalse, scan);
    self.utf8_size(SOURCE);
    self.asm.op(StoreFast, SIZE);
    self.translation_keys(KEYS);
    self.translation_items(KEYS, Self::translation_delta);
    self.load(SIZE);
    self.at_most(MAX_BYTES);
    self.asm.jump(JumpForward, done);

    self.asm.mark(scan);
    self.int(0);
    self.asm.op(StoreFast, SIZE);
    self.translation_items(SOURCE, |f| {
      f.callable(|b| {
        b.load(TABLE);
        b.attr("get");
      });
      f.global("$ord", true);
      f.load(ITEM);
      f.asm.op(Call, 1);
      f.load(ITEM);
      f.asm.op(Call, 2);
      f.asm.op(StoreFast, VALUE);
      f.check_replacement();
      f.load(SIZE);
      f.utf8_size(VALUE);
      f.asm.op(BinaryOp, ADD);
      f.asm.op(StoreFast, SIZE);
      f.load(SIZE);
      f.at_most(MAX_BYTES);
    });
    self.asm.mark(done);
    self.literal(Literal::None);
    self.asm.op(ReturnValue, 0);
  }

  // Only keys in the source can affect its size. Accumulate the full
  // signed change before comparing against the cap, since a deletion
  // may cancel an expansion listed earlier in the same dictionary.
  fn translation_delta(&mut self) {
    let skip = self.asm.label();
    for (bound, relation) in [(0, GE), (0x10ffff, LE)] {
      self.load(ITEM);
      self.int(bound);
      self.asm.op(CompareOp, relation);
      self.asm.jump(PopJumpIfFalse, skip);
    }
    self.global("$chr", true);
    self.load(ITEM);
    self.asm.op(Call, 1);
    self.asm.op(StoreFast, SCALAR);
    self.callable(|f| {
      f.load(SOURCE);
      f.attr("count");
    });
    self.load(SCALAR);
    self.asm.op(Call, 1);
    self.asm.op(StoreFast, HITS);
    self.load(HITS);
    self.int(0);
    self.asm.op(CompareOp, GT);
    self.asm.jump(PopJumpIfFalse, skip);
    self.pair(TABLE, ITEM);
    self.asm.op(BinarySubscript, 0);
    self.asm.op(StoreFast, VALUE);
    self.check_replacement();
    self.pair(SIZE, HITS);
    self.utf8_size(VALUE);
    self.utf8_size(SCALAR);
    self.asm.op(BinaryOp, SUB);
    self.asm.op(BinaryOp, MUL);
    self.asm.op(BinaryOp, ADD);
    self.asm.op(StoreFast, SIZE);
    self.asm.mark(skip);
  }
}
