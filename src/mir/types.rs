//! Retain the checker's type at each virtual local. Fill in compiler-only
//! operands from signatures and operation contracts before SSA renaming.
//! Never infer a nominal type from the width of an aggregate.

use super::*;
use crate::{
  ir::PythonOp,
  syntax::{Binary, Unary},
};

#[derive(Clone, Debug, Default)]
pub(crate) struct Hints {
  regs: Vec<Option<Ty>>,
  pub(crate) declared_result: Option<Box<Ty>>,
}

impl Hints {
  pub(crate) fn get(&self, reg: Reg) -> Option<&Ty> {
    self.regs.get(reg as usize)?.as_ref()
  }

  pub(crate) fn record(&mut self, reg: Reg, ty: &Ty) {
    if reg == 0 || *ty == Ty::Never {
      return;
    }
    let index = reg as usize;
    if self.regs.len() <= index {
      self.regs.resize_with(index + 1, || None);
    }
    self.regs[index].get_or_insert_with(|| ty.clone());
  }
}

pub(super) struct Signature {
  pub params: Vec<Ty>,
  pub result: Ty,
}

pub(super) fn signatures(program: &ir::Program) -> Vec<Signature> {
  program
    .functions
    .iter()
    .map(|f| Signature {
      params: f
        .params
        .iter()
        .enumerate()
        .map(|(n, ty)| {
          f.hints
            .get(n as Reg + 1)
            .unwrap_or(ty)
            .clone()
            .into_parameter_value()
        })
        .collect(),
      result: f
        .hints
        .declared_result
        .as_deref()
        .unwrap_or(&f.result)
        .clone(),
    })
    .collect()
}

pub(super) fn infer(
  f: &mut ir::Function,
  signature: &Signature,
  blocks: &[Block],
  signatures: &[Signature],
) -> Vec<Type> {
  let mut hints = std::mem::take(&mut f.hints);
  hints.regs.resize_with(f.locals as usize, || None);
  for (n, ty) in signature.params.iter().enumerate() {
    hints.record(n as Reg + 1, ty);
  }
  for block in blocks {
    match &block.terminator {
      Terminator::Return { value, .. } => hints.record(*value, &signature.result),
      Terminator::Catch {
        handler, filter, ..
      } => {
        if let Some(r) = blocks[handler.target].input {
          let raw = match filter {
            Ty::Union(_) => Ty::EXCEPTION,
            ty => ty.clone(),
          };
          hints.record(r, &raw);
        }
      }
      Terminator::EnterPython { body: e, .. } => {
        if let Some(r) = blocks[e.target].input {
          hints.record(r, &Ty::PyObject);
        }
      }
      _ => {}
    }
  }
  let mut copies = Vec::new();
  let mut record = |result: Option<Reg>, operation: &Operation| {
    let (Some(dest), Operation::Eval(op)) = (result, operation) else {
      return;
    };
    if let Op::Copy(src) = op {
      copies.push((dest as usize, *src as usize));
    } else if hints.regs[dest as usize].is_none()
      && let Some(ty) = operation_type(op, &hints.regs, signatures)
    {
      hints.record(dest, &ty);
    }
  };
  for block in blocks {
    for inst in &block.instructions {
      record(inst.result, &inst.operation);
    }
    if let Terminator::Invoke {
      operation, normal, ..
    } = &block.terminator
    {
      record(blocks[normal.target].input, operation);
    }
  }
  // A join can have been created before its arms. Propagate evidence
  // in either direction, preserving any explicit coercion on a copy.
  for (a, b) in copies.iter().chain(copies.iter().rev()).copied() {
    match (&hints.regs[a], &hints.regs[b]) {
      (None, Some(ty)) => hints.regs[a] = Some(ty.clone()),
      (Some(ty), None) => hints.regs[b] = Some(ty.clone()),
      _ => {}
    }
  }
  let mut types: Vec<_> = hints
    .regs
    .into_iter()
    .map(|ty| match ty {
      None => Type::Word,
      Some(Ty::PythonDynamic) => Type::Goo(Ty::PyObject),
      Some(ty) => Type::Goo(ty),
    })
    .collect();
  types[0] = Type::Environment;
  types
}

fn operation_type(op: &Op, hints: &[Option<Ty>], signatures: &[Signature]) -> Option<Ty> {
  use goo_runtime::{Access, Sequence as Seq};
  use ir::KeyOperation;
  let get = |r: &Reg| hints[*r as usize].as_ref();
  Some(match op {
    Op::Int(_)
    | Op::ResultTag(_)
    | Op::Length(_)
    | Op::StrLength(_)
    | Op::StrOffset(..)
    | Op::SeekCursor { .. }
    | Op::PrevCursor(..)
    | Op::ByteIndex(..) => Ty::I32,
    Op::Str(_)
    | Op::ExceptionName(_)
    | Op::ExceptionMessage(_)
    | Op::IntToStr(_)
    | Op::StrIndex(..)
    | Op::ReadScalar(..)
    | Op::FinishText(_)
    | Op::Format(..)
    | Op::JoinScalars { .. } => Ty::Str,
    Op::TilePlan(_) => Ty::PyObject,
    Op::BytesFromList(_) | Op::FinishBytes(_) => Ty::Bytes,
    Op::ArrayFromList(_) | Op::ArrayWithPrefix(..) => Ty::ByteArray,
    Op::Unit => Ty::NoneType,
    Op::Bool(_)
    | Op::ExceptionIs(..)
    | Op::StrEqual(..)
    | Op::Classify(..)
    | Op::Unary(Unary::Not, _)
    | Op::Binary(
      Binary::Eq
      | Binary::Ne
      | Binary::Lt
      | Binary::Gt
      | Binary::Le
      | Binary::Ge
      | Binary::In
      | Binary::And
      | Binary::Or,
      ..,
    ) => Ty::Bool,
    Op::Unary(..) | Op::Binary(..) => Ty::I32,
    Op::Scalar(s) => s.kind().into(),
    Op::Apply(primitive, ..) => primitive.result()?.into(),
    Op::ModularPower(..) => Ty::Int,
    Op::Divmod(op, ..) => Ty::Tuple(vec![op.component().into(); 2]),
    Op::Sequence(seq, args) => match seq {
      Seq::Range => Ty::Range,
      Seq::Start
      | Seq::Stop
      | Seq::Step
      | Seq::RangeIndex
      | Seq::RangePosition
      | Seq::ViewIndex
      | Seq::Utf8Size
      | Seq::ByteMin
      | Seq::ByteMax
      | Seq::ViewMin
      | Seq::ViewMax => Ty::I32,
      Seq::RangeContains | Seq::RangeEqual | Seq::ReadOnly => Ty::Bool,
      Seq::Array | Seq::SpliceBytes | Seq::SpliceFromView | Seq::Replace => Ty::ByteArray,
      Seq::Freeze | Seq::ViewBytes => Ty::Bytes,
      Seq::View | Seq::SliceView => Ty::MemoryView,
      Seq::RangeText | Seq::SliceStr => Ty::Str,
      Seq::SliceList | Seq::SliceBytes | Seq::ReplaceList | Seq::SpliceList => {
        get(args.first()?)?.clone()
      }
      Seq::FloatRatio => Ty::Tuple(vec![Ty::Int, Ty::Int]),
      Seq::TextMap | Seq::ByteMap => return None,
    },
    Op::Text(op, _) if op.method.affix() => Ty::Bool,
    Op::Text(op, _) if op.method.accepts_octet() => Ty::I32,
    Op::Text(op, _)
      if op.method == goo_runtime::TextMethod::Join
        && op.source == goo_runtime::TextSource::Str =>
    {
      Ty::Str
    }
    Op::Keyed(_, Access::Contains, ..)
    | Op::GenericKey(KeyOperation::Table(_, Access::Contains) | KeyOperation::Equal, ..) => {
      Ty::Bool
    }
    Op::Keyed(_, Access::Index, r, _)
    | Op::GenericKey(KeyOperation::Table(_, Access::Index), _, r, _) => match get(r)? {
      Ty::Dict(_, item) => (**item).clone(),
      _ => return None,
    },
    Op::Call(id, _) => signatures[*id].result.clone(),
    Op::Closure(id, _) => Ty::function(
      signatures[*id].params.clone(),
      signatures[*id].result.clone(),
    ),
    Op::Invoke(r, _) => match get(r)? {
      Ty::Function(_, result) => (**result).clone(),
      _ => return None,
    },
    Op::Field(r, index) => match get(r)? {
      Ty::Tuple(fields) => fields.get(*index as usize)?.clone(),
      Ty::Union(_) | Ty::Enum(..) if *index == 0 => Ty::I32,
      _ => return None,
    },
    Op::Index(r, _) => match get(r)? {
      Ty::List(item) => (**item).clone(),
      _ => return None,
    },
    Op::GrowList(r, _)
    | Op::ListWithPrefix(r, _)
    | Op::ListConcat(r, _)
    | Op::ListRepeat(r, _)
    | Op::Concat(r, _)
    | Op::ConcatView(r, _) => get(r)?.clone(),
    Op::Python(op) => match &**op {
      PythonOp::Convert(kind, _) => (*kind).into(),
      PythonOp::Checked { ty, .. } | PythonOp::Dictionary { ty, .. } => ty.clone(),
      PythonOp::IsEnd(..)
      | PythonOp::Identical(..)
      | PythonOp::Contains(..)
      | PythonOp::Matches { .. }
      | PythonOp::Subclass { .. } => Ty::Bool,
      PythonOp::RequireOverload { .. } => Ty::I32,
      PythonOp::Repr(_) => Ty::Str,
      PythonOp::SetItem(..)
      | PythonOp::SetAttribute(..)
      | PythonOp::PushArgument { .. }
      | PythonOp::MergeKeywords { .. } => Ty::NoneType,
      PythonOp::Unpack(..) | PythonOp::UnpackRest(..) => return None,
      _ => Ty::PyObject,
    },
    _ => return None,
  })
}
