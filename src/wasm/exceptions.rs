//! A private tag carries the portable exception class across calls.
//! Traps and foreign host exceptions cannot match this tag.
use super::*;
use crate::ir::Reg;
use goo_runtime::ExceptionKind;
use wasm_encoder::BlockType::Empty;

pub(super) fn protect(w: &mut InstructionSink<'_>) {
  w.block(BlockType::Result(ValType::I32))
    .try_table(Empty, [Catch::One { tag: 0, label: 0 }]);
}

// The normal branch must have already left the protected region.
pub(super) fn caught(w: &mut InstructionSink<'_>) {
  w.end().unreachable().end();
}

pub(super) fn fail(w: &mut InstructionSink<'_>, enabled: bool, kind: ExceptionKind) {
  if enabled {
    w.i32_const(kind as i32).throw(0);
  } else {
    w.unreachable();
  }
}

pub(super) fn matches(w: &mut InstructionSink<'_>, error: Reg, kinds: &[ExceptionKind]) {
  let accepted = ExceptionKind::ALL
    .iter()
    .filter(|&&candidate| kinds.iter().any(|kind| kind.accepts(candidate)));
  for (i, &candidate) in accepted.enumerate() {
    w.local_get(error).i32_const(candidate as i32).i32_eq();
    if i > 0 {
      w.i32_or();
    }
  }
}

pub(super) fn text(kind: ExceptionKind, op: &Op) -> Constant {
  Constant::Str(
    if matches!(op, Op::ExceptionName(_)) {
      kind.name()
    } else {
      kind.message()
    }
    .into(),
  )
}

pub(super) fn describe(w: &mut InstructionSink<'_>, layout: &Layout, error: Reg, op: &Op) {
  // Only link the strings for the requested projection.
  for (i, &kind) in ExceptionKind::ALL.iter().enumerate() {
    w.i32_const(layout.literals[&text(kind, op)]);
    if i > 0 {
      w.local_get(error).i32_const(kind as i32).i32_ne().select();
    }
  }
}
