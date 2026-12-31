//! Bind optional Python accelerators once, independently of source imports.

use super::*;
use crate::{
  ir::{Inst, Op, Reg},
  syntax::Binary,
};

const MODULE: &str = "_goo_runtime";
const ADD: &str = "$add_i32";
const CHECKED_ADD: &str = "$checked_add_i32";

fn forwards_add(function: &Function) -> bool {
  function.params == [Ty::I32, Ty::I32]
    && function.result == Ty::I32
    && function.python_defaults.is_empty()
    && matches!(
      function.body.as_slice(),
      [Inst::Set(dest, Op::Binary(Binary::Add, a, b)), Inst::Return(result)]
        if dest == result && matches!((*a, *b), (1, 2) | (2, 1))
    )
}

impl Builder {
  pub(super) fn link_runtime(&mut self, program: &Program) -> Result<()> {
    let mut add = false;
    program.visit_ops(|op| add |= matches!(op, Op::Binary(Binary::Add, ..)));
    let tiles = program
      .python_imports
      .as_ref()
      .is_some_and(|imports| imports.contains(crate::tilelang::CACHE));
    if !add && !tiles {
      return Ok(());
    }
    let exports = program
      .functions
      .iter()
      .any(|f| f.python_export() && forwards_add(f));

    let failed = self.asm.label();
    let rethrow = self.asm.label();
    let ready = self.asm.label();
    self.int(0);
    self.literal(Literal::None);
    let module = self.name(MODULE);
    self.asm.protect(Some(failed), 0);
    self.asm.op(ImportName, module);
    self.asm.protect(None, 0);
    if tiles {
      if add {
        self.asm.op(Copy, 1);
      }
      self.store_name("$tile_runtime");
    }
    if add {
      self.attr("add_i32");
      if exports {
        self.asm.op(Copy, 1);
        self.store_name(CHECKED_ADD);
      }
      self.store_name(ADD);
    }
    self.asm.jump(JumpForward, ready);

    // A missing dependency *inside* an installed extension is an error.
    // The handler receives lasti and the exception, as in try_python.
    self.asm.mark(failed);
    self.load_name("ModuleNotFoundError");
    self.asm.op(CheckExcMatch, 0);
    self.asm.jump(PopJumpIfFalse, rethrow);
    self.asm.op(Copy, 1);
    self.attr("name");
    self.text(MODULE);
    self.asm.op(CompareOp, emit::EQ);
    self.asm.jump(PopJumpIfFalse, rethrow);
    self.asm.op(PopTop, 0);
    self.asm.op(PopTop, 0);

    if tiles {
      self.literal(Literal::None);
      self.store_name("$tile_runtime");
    }
    if add {
      self.define(ADD, self.fallback_add()?);
    }
    if exports {
      let mut entry = Builder::new(self.asm.version, CHECKED_ADD, 2, 2, false);
      for arg in 0..2 {
        inputs::require(&mut entry, &Ty::I32, arg, "expected i32");
      }
      entry.add_i32(0, 1);
      entry.asm.op(ReturnValue, 0);
      self.define(CHECKED_ADD, entry.finish()?);
    }
    self.asm.jump(JumpForward, ready);
    self.asm.mark(rethrow);
    self.asm.op(Reraise, 1);
    self.asm.mark(ready);
    Ok(())
  }

  fn fallback_add(&self) -> Result<Code> {
    // Internal operands are exact integers. Most loop increments stay in
    // range. Only perform the masking arithmetic on an out-of-range sum.
    let mut f = Builder::new(self.asm.version, ADD, 2, 2, false);
    f.load(0);
    f.load(1);
    f.asm.op(BinaryOp, emit::ADD);
    let wrap = f.asm.label();
    for (limit, compare) in [(i32::MIN, emit::LT), (i32::MAX, emit::GT)] {
      f.asm.op(Copy, 1);
      f.int(i64::from(limit));
      f.asm.op(CompareOp, compare);
      f.asm.jump(PopJumpIfTrue, wrap);
    }
    f.asm.op(ReturnValue, 0);
    f.asm.mark(wrap);
    f.wrap();
    f.asm.op(ReturnValue, 0);
    f.finish()
  }

  pub(super) fn add_i32(&mut self, left: Reg, right: Reg) {
    self.global(ADD, true);
    self.load(left);
    self.load(right);
    self.asm.op(Call, 2);
  }

  // A complete forwarding wrapper can delegate both exact-type checks and
  // wrapping to the intrinsic. Keep normal validation for unused inputs,
  // defaults, effects, and expressions that read either operand elsewhere.
  pub(super) fn forward_add(&mut self, function: &Function) -> bool {
    if !forwards_add(function) {
      return false;
    }
    // Addition is commutative. Validate in parameter order even for b + a.
    self.global(CHECKED_ADD, true);
    self.load(0);
    self.load(1);
    self.asm.op(Call, 2);
    self.asm.op(ReturnValue, 0);
    true
  }
}
