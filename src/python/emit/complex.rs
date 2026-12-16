//! Keep complex arithmetic identical to the constant evaluator. CPython
//! 3.14 changed signed-zero handling for mixed operands and the treatment
//! of infinities in complex multiplication and division.

use super::*;

const PRODUCT: &str = "$complex_mul";
const QUOTIENT: &str = "$complex_div";

impl Builder {
  pub(in crate::python) fn link_complex_helpers(&mut self, caller: &Self) -> Result<()> {
    for name in [PRODUCT, QUOTIENT] {
      if caller.names.contains_key(name) && !self.names.contains_key(name) {
        self.define(name, arithmetic(self.asm.version, name)?);
      }
    }
    Ok(())
  }

  pub(super) fn complex_binary(&mut self, p: Primitive, a: Reg, b: Reg, op: u32) {
    let helper = match op {
      MUL => Some(PRODUCT),
      TRUE_DIV => Some(QUOTIENT),
      _ => None,
    };
    if let Some(name) = helper {
      self.global(name, true);
    }
    // Promote real operands for arithmetic only. Comparisons must keep
    // integer operands exact even beyond the precision of a float.
    for (reg, kind) in [(a, p.lhs), (b, p.rhs.unwrap())] {
      if kind == Kind::Complex {
        self.load(reg);
      } else {
        self.global("$complex", true);
        self.load(reg);
        self.asm.op(Call, 1);
      }
    }
    if helper.is_some() {
      self.asm.op(Call, 2);
    } else {
      self.asm.op(BinaryOp, op);
    }
  }
}

// Slots 0 and 1 hold the two arguments. Extract the four components once.
const A: Reg = 2;
const B: Reg = 3;
const C: Reg = 4;
const D: Reg = 5;
const RATIO: Reg = 6;
const DENOM: Reg = 7;

fn arithmetic(version: Version, name: &str) -> Result<Code> {
  let mut f = Builder::new(version, name, 2, if name == PRODUCT { 6 } else { 8 }, false);
  for (arg, field, local) in [
    (0, "real", A),
    (0, "imag", B),
    (1, "real", C),
    (1, "imag", D),
  ] {
    f.load(arg);
    f.attr(field);
    f.asm.op(StoreFast, local);
  }
  if name == PRODUCT {
    f.global("$complex", true);
    // (ac - bd) + (bc + ad)j
    for (x, y, op) in [(A, B, SUB), (B, A, ADD)] {
      f.pair(x, C);
      f.asm.op(BinaryOp, MUL);
      f.pair(y, D);
      f.asm.op(BinaryOp, MUL);
      f.asm.op(BinaryOp, op);
    }
    f.asm.op(Call, 2);
    f.asm.op(ReturnValue, 0);
  } else {
    // An unordered real component would otherwise select an imaginary
    // component of zero as the divisor. Both quotient parts are NaN.
    f.pair(C, C);
    f.asm.op(CompareOp, NE);
    let ordered = f.asm.label();
    f.asm.jump(PopJumpIfFalse, ordered);
    f.global("$complex", true);
    f.pair(C, C);
    f.asm.op(Call, 2);
    f.asm.op(ReturnValue, 0);
    f.asm.mark(ordered);
    let imag_larger = f.asm.label();
    for component in [C, D] {
      f.global("$abs", true);
      f.load(component);
      f.asm.op(Call, 1);
    }
    f.asm.op(CompareOp, GE);
    f.asm.jump(PopJumpIfFalse, imag_larger);
    quotient(&mut f, C, D);
    f.asm.mark(imag_larger);
    quotient(&mut f, D, C);
  }
  f.finish()
}

// Divide through by the larger component, as in runtime/src/scalar/numbers.rs.
// A zero divisor raises on the first float division.
fn quotient(f: &mut Builder, major: Reg, minor: Reg) {
  f.pair(minor, major);
  f.asm.op(BinaryOp, TRUE_DIV);
  f.asm.op(StoreFast, RATIO);
  f.load(major);
  f.pair(minor, RATIO);
  f.asm.op(BinaryOp, MUL);
  f.asm.op(BinaryOp, ADD);
  f.asm.op(StoreFast, DENOM);
  f.global("$complex", true);
  for (x, y, op) in [(A, B, ADD), (B, A, SUB)] {
    f.load(x);
    if major == D {
      f.load(RATIO);
      f.asm.op(BinaryOp, MUL);
    }
    f.load(y);
    if major == C {
      f.load(RATIO);
      f.asm.op(BinaryOp, MUL);
    }
    f.asm.op(BinaryOp, op);
    f.load(DENOM);
    f.asm.op(BinaryOp, TRUE_DIV);
  }
  f.asm.op(Call, 2);
  f.asm.op(ReturnValue, 0);
}
