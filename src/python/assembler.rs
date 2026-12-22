//! Symbolic assembler for CPython wordcode. Opcode numbers, argument
//! layouts and cache counts follow CPython's opcode_ids.h and
//! internal/pycore_opcode_metadata.h. Jumps count two-byte code units.

use super::{Result, Version};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Byte {
  BeforeWith,
  CheckExcMatch,
  Copy,
  LoadSpecial,
  PopExcept,
  PopJumpIfTrue,
  PushExcInfo,
  Reraise,
  Swap,
  WithExceptStart,
  MakeFunction,
  SetFunctionAttribute,
  NotTaken,
  PopTop,
  PushNull,
  ReturnValue,
  ToBool,
  UnaryInvert,
  UnaryNegative,
  UnaryNot,
  UnpackSequence,
  UnpackEx,
  BinaryOp,
  BinarySubscript,
  BuildList,
  BuildMap,
  BuildSlice,
  BuildTuple,
  Call,
  CallFunctionEx,
  CallIntrinsic1,
  CallKw,
  KwNames,
  CompareOp,
  ContainsOp,
  DictMerge,
  ExtendedArg,
  ImportName,
  IsOp,
  JumpBackward,
  JumpForward,
  ListAppend,
  ListExtend,
  LoadAttr,
  LoadConst,
  LoadFastCheck,
  DeleteFast,
  LoadGlobal,
  LoadName,
  PopJumpIfFalse,
  RaiseVarargs,
  StoreAttr,
  StoreFast,
  StoreName,
  StoreSubscript,
  Resume,
}

impl Byte {
  fn id(self, version: Version) -> u8 {
    use Byte::*;
    // Each row lists CPython 3.12, 3.13, and 3.14 in order.
    let ids = match self {
      BeforeWith => [53, 2, 0],
      CheckExcMatch => [36, 7, 6],
      Copy => [120, 61, 59],
      LoadSpecial => [0, 0, 95],
      PopExcept => [89, 31, 29],
      PopJumpIfTrue => [115, 100, 103],
      PushExcInfo => [35, 33, 32],
      Reraise => [119, 102, 105],
      Swap => [99, 115, 117],
      WithExceptStart => [49, 44, 43],
      MakeFunction => [132, 26, 23],
      SetFunctionAttribute => [0, 106, 108],
      NotTaken => [0, 0, 28],
      PopTop => [1, 32, 31],
      PushNull => [2, 34, 33],
      ReturnValue => [83, 36, 35],
      ToBool => [0, 40, 39],
      UnaryInvert => [15, 41, 40],
      UnaryNegative => [11, 42, 41],
      UnaryNot => [12, 43, 42],
      UnpackSequence => [92, 117, 119],
      UnpackEx => [94, 116, 118],
      BinaryOp => [122, 45, 44],
      BinarySubscript => [25, 5, 0],
      BuildList => [103, 47, 46],
      BuildMap => [105, 48, 47],
      BuildSlice => [133, 50, 49],
      BuildTuple => [102, 52, 51],
      Call => [171, 53, 52],
      CallFunctionEx => [142, 54, 4],
      CallIntrinsic1 => [173, 55, 53],
      CallKw => [0, 57, 55],
      KwNames => [172, 0, 0],
      CompareOp => [107, 58, 56],
      DictMerge => [164, 68, 66],
      ExtendedArg => [144, 71, 69],
      ImportName => [108, 75, 73],
      IsOp => [117, 76, 74],
      ContainsOp => [118, 59, 57],
      JumpBackward => [140, 77, 75],
      JumpForward => [110, 79, 77],
      ListAppend => [145, 80, 78],
      ListExtend => [162, 81, 79],
      LoadAttr => [106, 82, 80],
      LoadConst => [100, 83, 82],
      LoadFastCheck => [127, 87, 88],
      DeleteFast => [126, 65, 63],
      LoadGlobal => [116, 91, 92],
      LoadName => [101, 92, 93],
      PopJumpIfFalse => [114, 97, 100],
      RaiseVarargs => [130, 101, 104],
      StoreAttr => [95, 108, 110],
      StoreFast => [125, 110, 112],
      StoreName => [90, 114, 116],
      StoreSubscript => [60, 39, 38],
      Resume => [151, 149, 128],
    };
    let id = ids[version as usize];
    assert_ne!(id, 0, "opcode {self:?} unavailable on {version:?}");
    id
  }

  fn caches(self, version: Version) -> u32 {
    use Byte::*;
    match self {
      ToBool | Call => 3,
      CallKw if version == Version::Py314 => 3,
      LoadGlobal | StoreAttr => 4,
      LoadAttr => 9,
      JumpBackward | PopJumpIfFalse | PopJumpIfTrue if version == Version::Py312 => 0,
      ContainsOp => u32::from(version != Version::Py312),
      CompareOp | JumpBackward | PopJumpIfFalse | PopJumpIfTrue | BinarySubscript
      | StoreSubscript | UnpackSequence => 1,
      BinaryOp if version == Version::Py314 => 5,
      BinaryOp => 1,
      _ => 0,
    }
  }

  /// Minimum inputs, then number left in their place. Each instruction in
  /// the emitted subset has identical effects on both outgoing edges.
  fn stack(self, arg: u32, version: Version) -> (u32, u32) {
    use Byte::*;
    match self {
      ExtendedArg | KwNames | NotTaken | Resume | JumpBackward | JumpForward | DeleteFast => (0, 0),
      PushNull | LoadConst | LoadFastCheck | LoadName => (0, 1),
      LoadGlobal => (0, 1 + (arg & 1)),
      LoadAttr => (1, 1 + (arg & 1)),
      PopTop | ReturnValue | StoreFast | StoreName | PopJumpIfFalse | PopJumpIfTrue | PopExcept => {
        (1, 0)
      }
      BeforeWith | LoadSpecial | PushExcInfo => (1, 2),
      CheckExcMatch => (2, 2),
      Copy => (arg, arg + 1),
      Swap => (arg, arg),
      Reraise => (arg + 1, arg),
      WithExceptStart if version == Version::Py314 => (5, 6),
      WithExceptStart => (4, 5),
      MakeFunction => (1 + arg.count_ones(), 1),
      SetFunctionAttribute => (2, 1),
      UnaryInvert | UnaryNegative | UnaryNot | ToBool => (1, 1),
      BinaryOp | BinarySubscript | CompareOp | ContainsOp | IsOp | ImportName => (2, 1),
      BuildList | BuildSlice | BuildTuple => (arg, 1),
      UnpackSequence => (1, arg),
      UnpackEx => (1, (arg & 255) + 1 + (arg >> 8)),
      Call => (arg + 2, 1),
      CallKw => (arg + 3, 1),
      ListAppend | ListExtend => (arg + 1, arg),
      BuildMap => (arg * 2, 1),
      CallIntrinsic1 => (1, 1),
      CallFunctionEx => (
        if version == Version::Py314 {
          4
        } else {
          3 + (arg & 1)
        },
        1,
      ),
      DictMerge => (arg + 4, arg + 3),
      StoreAttr => (2, 0),
      StoreSubscript => (3, 0),
      RaiseVarargs => (arg, 0),
    }
  }
}

#[derive(Clone, Copy)]
pub(super) struct Label(usize);

struct Protected {
  start: usize,
  end: usize,
  handler: Label,
  depth: u32,
}

struct Instruction {
  op: Byte,
  arg: u32,
  target: Option<Label>,
}

impl Instruction {
  fn prefixes(&self) -> u32 {
    (32 - self.arg.leading_zeros()).saturating_sub(1) / 8
  }

  fn width(&self, version: Version) -> u32 {
    1 + self.prefixes() + self.op.caches(version)
  }
}

#[derive(Default)]
pub(super) struct Assembler {
  pub version: Version,
  instructions: Vec<Instruction>,
  labels: Vec<Option<usize>>,
  handler: Option<(usize, Label, u32)>,
  protected: Vec<Protected>,
}

impl Assembler {
  pub fn new(version: Version) -> Self {
    Self {
      version,
      ..Self::default()
    }
  }

  pub fn op(&mut self, op: Byte, arg: u32) {
    let (op, arg) = match (self.version, op) {
      (Version::Py312, Byte::ToBool) => return,
      (Version::Py312, Byte::CompareOp) => (op, ((arg >> 5) << 4) | (arg & 15)),
      (Version::Py314, Byte::BinarySubscript) => (Byte::BinaryOp, 26),
      _ => (op, arg),
    };
    self.instructions.push(Instruction {
      op,
      arg,
      target: None,
    });
  }

  pub fn label(&mut self) -> Label {
    let id = self.labels.len();
    self.labels.push(None);
    Label(id)
  }

  pub fn mark(&mut self, label: Label) {
    self.labels[label.0] = Some(self.instructions.len());
  }

  pub fn jump(&mut self, op: Byte, label: Label) {
    self.instructions.push(Instruction {
      op,
      arg: 0,
      target: Some(label),
    });
    if matches!(op, Byte::PopJumpIfFalse | Byte::PopJumpIfTrue) && self.version == Version::Py314 {
      self.op(Byte::NotTaken, 0);
    }
  }

  // CPython stores disjoint ranges. An inner manager temporarily replaces
  // the outer handler, including when exiting early or handling an error.
  pub fn protect(&mut self, target: Option<Label>, depth: u32) {
    let end = self.instructions.len();
    if let Some((start, handler, depth)) = self.handler
      && start < end
    {
      self.protected.push(Protected {
        start,
        end,
        handler,
        depth,
      });
    }
    self.handler = target.map(|label| (end, label, depth));
  }

  pub fn has_handler(&self) -> bool {
    self.handler.is_some()
  }

  pub fn protection(&self) -> (Option<Label>, u32) {
    self
      .handler
      .map_or((None, 0), |(_, handler, depth)| (Some(handler), depth))
  }

  // Each new EXTENDED_ARG can stretch other jumps. Starting at the
  // smallest width makes all updates monotonic until the layout is stable.
  fn resolve(&mut self) -> Result<Vec<u32>> {
    loop {
      let mut offsets = Vec::with_capacity(self.instructions.len() + 1);
      offsets.push(0u32);
      for inst in &self.instructions {
        let offset = offsets
          .last()
          .unwrap()
          .checked_add(inst.width(self.version))
          .ok_or("CPython function too large")?;
        offsets.push(offset);
      }
      let mut changed = false;
      for (i, inst) in self.instructions.iter_mut().enumerate() {
        let Some(label) = inst.target else {
          continue;
        };
        let index = self.labels[label.0].ok_or("unresolved bytecode label")?;
        let dest = offsets[index];
        let base = offsets[i + 1];
        let old = inst.width(self.version);
        inst.arg = if inst.op == Byte::JumpBackward {
          base.checked_sub(dest)
        } else {
          dest.checked_sub(base)
        }
        .ok_or("invalid bytecode branch direction")?;
        changed |= inst.width(self.version) != old;
      }
      if !changed {
        return Ok(offsets);
      }
    }
  }

  fn stack_size(&self) -> Result<u32> {
    let mut work = vec![(0, 0u32)];
    for range in &self.protected {
      // Every handler receives the previous instruction offset and exception.
      let pc = self.labels[range.handler.0].ok_or("unresolved exception handler")?;
      work.push((pc, range.depth + 2));
    }
    let mut heights = vec![None; self.instructions.len()];
    let mut max = 0;
    while let Some((pc, height)) = work.pop() {
      let inst = self
        .instructions
        .get(pc)
        .ok_or("control reaches the end of a code object")?;
      if let Some(known) = heights[pc] {
        if known != height {
          return Err(format!("inconsistent stack height at instruction {pc}"));
        }
        continue;
      }
      heights[pc] = Some(height);
      let (take, give) = inst.op.stack(inst.arg, self.version);
      let after = height
        .checked_sub(take)
        .ok_or_else(|| format!("stack underflow at instruction {pc} ({:?})", inst.op))?
        + give;
      max = max.max(height).max(after);
      if let Some(label) = inst.target {
        work.push((self.labels[label.0].unwrap(), after));
      }
      match inst.op {
        Byte::JumpForward | Byte::JumpBackward | Byte::Reraise => (),
        Byte::RaiseVarargs => {
          let first = self.protected.partition_point(|range| range.end <= pc);
          let depth = self
            .protected
            .get(first)
            .filter(|range| range.start <= pc)
            .map_or(0, |range| range.depth);
          if after != depth {
            return Err(format!("unbalanced stack at instruction {pc}"));
          }
        }
        Byte::ReturnValue => {
          if after != 0 {
            return Err(format!("unbalanced stack at instruction {pc}"));
          }
        }
        _ => work.push((pc + 1, after)),
      }
    }
    for range in &self.protected {
      if heights[range.start..range.end]
        .iter()
        .flatten()
        .any(|&h| h < range.depth)
      {
        return Err(format!(
          "invalid exception stack depth at instruction {}",
          range.start
        ));
      }
    }
    Ok(max)
  }

  fn exception_table(&self, offsets: &[u32]) -> Vec<u8> {
    // Six-bit groups, most significant first. Bit 6 continues a
    // number and bit 7 marks the start of a new table entry.
    fn number(out: &mut Vec<u8>, value: u32, mut marker: u8) {
      let high = (value.max(1).ilog2() / 6) * 6;
      for shift in (0..=high).rev().step_by(6) {
        let part = ((value >> shift) & 63) as u8;
        out.push(marker | part | if shift > 0 { 64 } else { 0 });
        marker = 0;
      }
    }
    let mut out = vec![];
    for range in &self.protected {
      let start = offsets[range.start];
      number(&mut out, start, 128);
      number(&mut out, offsets[range.end] - start, 0);
      number(&mut out, offsets[self.labels[range.handler.0].unwrap()], 0);
      number(&mut out, (range.depth << 1) | 1, 0);
    }
    out
  }

  pub fn finish(self) -> Result<(Vec<u8>, u32, Vec<u8>)> {
    self.finish_with(|_, _, _| {})
  }

  // Observe the final word offsets, after resolving variable-width jumps.
  // Caches take up space but are never executed as separate instructions.
  pub fn finish_with(
    mut self,
    mut visit: impl FnMut(usize, Byte, u32),
  ) -> Result<(Vec<u8>, u32, Vec<u8>)> {
    self.protect(None, 0);
    let offsets = self.resolve()?;
    let stack_size = self.stack_size()?;
    let table = self.exception_table(&offsets);
    let mut bytes = Vec::new();
    for inst in self.instructions {
      for prefix in (1..=inst.prefixes()).rev() {
        visit(bytes.len(), Byte::ExtendedArg, inst.arg >> (prefix * 8));
        bytes.extend([
          Byte::ExtendedArg.id(self.version),
          (inst.arg >> (prefix * 8)) as u8,
        ]);
      }
      visit(bytes.len(), inst.op, inst.arg);
      bytes.extend([inst.op.id(self.version), inst.arg as u8]);
      bytes.resize(bytes.len() + 2 * inst.op.caches(self.version) as usize, 0);
    }
    Ok((bytes, stack_size, table))
  }
}

#[cfg(test)]
mod tests {
  use super::{Assembler, Byte::*};

  #[test]
  fn extended_operands_and_jump_relaxation() {
    let mut a = Assembler::default();
    let start = a.label();
    let end = a.label();
    a.mark(start);
    a.op(LoadConst, 65537);
    a.jump(PopJumpIfFalse, end);
    for _ in 0..130 {
      a.op(LoadConst, 1);
      a.op(PopTop, 0);
    }
    a.jump(JumpBackward, start);
    a.mark(end);
    a.op(LoadConst, 0);
    a.op(ReturnValue, 0);
    let (bytes, peak, table) = a.finish().unwrap();
    assert!(table.is_empty());
    assert_eq!(peak, 1);
    assert_eq!(&bytes[..6], &[69, 1, 69, 0, 82, 1]);
    assert_eq!(&bytes[6..12], &[69, 1, 100, 8, 0, 0]);
    assert_eq!(
      &bytes[bytes.len() - 10..bytes.len() - 4],
      &[69, 1, 75, 14, 0, 0]
    );
  }

  #[test]
  fn invalid_stack_is_rejected_before_serialization() {
    let mut a = Assembler::default();
    a.op(ReturnValue, 0);
    assert!(a.finish().unwrap_err().contains("underflow"));
  }

  #[test]
  fn exception_handlers_cannot_restore_more_slots_than_the_body_has() {
    let mut a = Assembler::default();
    let handler = a.label();
    a.protect(Some(handler), 1);
    a.op(LoadConst, 0);
    a.protect(None, 0);
    a.op(ReturnValue, 0);
    a.mark(handler);
    a.op(Reraise, 1);
    assert!(
      a.finish()
        .unwrap_err()
        .contains("invalid exception stack depth")
    );
  }
}
