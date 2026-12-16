//! Symbolic assembler for CPython wordcode. Opcode numbers, argument
//! layouts and cache counts follow CPython's opcode_ids.h and
//! internal/pycore_opcode_metadata.h. Jumps count two-byte code units.

use super::{Result, Version};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Byte {
  MakeFunction,
  NotTaken,
  PopTop,
  PushNull,
  ReturnValue,
  ToBool,
  UnaryInvert,
  UnaryNegative,
  UnaryNot,
  BinaryOp,
  BinarySubscript,
  BuildList,
  BuildTuple,
  Call,
  CallKw,
  KwNames,
  CompareOp,
  ExtendedArg,
  ImportName,
  IsOp,
  JumpBackward,
  JumpForward,
  ListAppend,
  LoadAttr,
  LoadConst,
  LoadFastCheck,
  LoadGlobal,
  LoadName,
  PopJumpIfFalse,
  RaiseVarargs,
  StoreFast,
  StoreName,
  Resume,
}

impl Byte {
  fn id(self, version: Version) -> u8 {
    use Byte::*;
    // Each row lists CPython 3.12, 3.13, and 3.14 in order.
    let ids = match self {
      MakeFunction => [132, 26, 23],
      NotTaken => [0, 0, 28],
      PopTop => [1, 32, 31],
      PushNull => [2, 34, 33],
      ReturnValue => [83, 36, 35],
      ToBool => [0, 40, 39],
      UnaryInvert => [15, 41, 40],
      UnaryNegative => [11, 42, 41],
      UnaryNot => [12, 43, 42],
      BinaryOp => [122, 45, 44],
      BinarySubscript => [25, 5, 0],
      BuildList => [103, 47, 46],
      BuildTuple => [102, 52, 51],
      Call => [171, 53, 52],
      CallKw => [0, 57, 55],
      KwNames => [172, 0, 0],
      CompareOp => [107, 58, 56],
      ExtendedArg => [144, 71, 69],
      ImportName => [108, 75, 73],
      IsOp => [117, 76, 74],
      JumpBackward => [140, 77, 75],
      JumpForward => [110, 79, 77],
      ListAppend => [145, 80, 78],
      LoadAttr => [106, 82, 80],
      LoadConst => [100, 83, 82],
      LoadFastCheck => [127, 87, 88],
      LoadGlobal => [116, 91, 92],
      LoadName => [101, 92, 93],
      PopJumpIfFalse => [114, 97, 100],
      RaiseVarargs => [130, 101, 104],
      StoreFast => [125, 110, 112],
      StoreName => [90, 114, 116],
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
      LoadGlobal => 4,
      LoadAttr => 9,
      JumpBackward | PopJumpIfFalse if version == Version::Py312 => 0,
      CompareOp | JumpBackward | PopJumpIfFalse | BinarySubscript => 1,
      BinaryOp if version == Version::Py314 => 5,
      BinaryOp => 1,
      _ => 0,
    }
  }

  /// Minimum inputs, then number left in their place. Each instruction in
  /// the emitted subset has identical effects on both outgoing edges.
  fn stack(self, arg: u32) -> (u32, u32) {
    use Byte::*;
    match self {
      ExtendedArg | KwNames | NotTaken | Resume | JumpBackward | JumpForward => (0, 0),
      PushNull | LoadConst | LoadFastCheck | LoadName => (0, 1),
      LoadGlobal => (0, 1 + (arg & 1)),
      LoadAttr => (1, 1 + (arg & 1)),
      PopTop | ReturnValue | StoreFast | StoreName | PopJumpIfFalse => (1, 0),
      UnaryInvert | UnaryNegative | UnaryNot | ToBool | MakeFunction => (1, 1),
      BinaryOp | BinarySubscript | CompareOp | IsOp | ImportName => (2, 1),
      BuildList | BuildTuple => (arg, 1),
      Call => (arg + 2, 1),
      CallKw => (arg + 3, 1),
      ListAppend => (arg + 1, arg),
      RaiseVarargs => (arg, 0),
    }
  }
}

#[derive(Clone, Copy)]
pub(super) struct Label(usize);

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
    if op == Byte::PopJumpIfFalse && self.version == Version::Py314 {
      self.op(Byte::NotTaken, 0);
    }
  }

  // Each new EXTENDED_ARG can stretch other jumps. Starting at the
  // smallest width makes all updates monotonic until the layout is stable.
  fn resolve(&mut self) -> Result<()> {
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
        return Ok(());
      }
    }
  }

  fn stack_size(&self) -> Result<u32> {
    let mut work = vec![(0, 0u32)];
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
      let (take, give) = inst.op.stack(inst.arg);
      let after = height
        .checked_sub(take)
        .ok_or_else(|| format!("stack underflow at instruction {pc} ({:?})", inst.op))?
        + give;
      max = max.max(after);
      if let Some(label) = inst.target {
        work.push((self.labels[label.0].unwrap(), after));
      }
      match inst.op {
        Byte::JumpForward | Byte::JumpBackward => (),
        Byte::ReturnValue | Byte::RaiseVarargs => {
          if after != 0 {
            return Err(format!("unbalanced stack at instruction {pc}"));
          }
        }
        _ => work.push((pc + 1, after)),
      }
    }
    Ok(max)
  }

  pub fn finish(mut self) -> Result<(Vec<u8>, u32)> {
    self.resolve()?;
    let stack_size = self.stack_size()?;
    let mut bytes = Vec::new();
    for inst in self.instructions {
      for prefix in (1..=inst.prefixes()).rev() {
        bytes.extend([
          Byte::ExtendedArg.id(self.version),
          (inst.arg >> (prefix * 8)) as u8,
        ]);
      }
      bytes.extend([inst.op.id(self.version), inst.arg as u8]);
      bytes.resize(bytes.len() + 2 * inst.op.caches(self.version) as usize, 0);
    }
    Ok((bytes, stack_size))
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
    let (bytes, peak) = a.finish().unwrap();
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
}
