//! Nullability uses ordinary union tags. An erased T can already be a
//! union or the singleton, so the caller supplies its layout when needed.
//! Negative layouts are plain values, 0 is None itself, and a positive
//! number counts the union's present members. Adding None always leaves
//! their tags intact. An opaque Python object can itself be Python None.

use super::*;
use crate::types::Outcome;

const PLAIN: i32 = -1;
const PY_OBJECT: i32 = -2;

impl Builder<'_, '_> {
  pub(super) fn safe_access(
    &mut self,
    receiver: &Expr,
    access: &Expr,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let input = self.expr(receiver, None)?;
    let payload = input.ty.present_type().ok_or_else(|| {
      receiver
        .span
        .error(format!(
          "`?.` requires a nullable receiver, found {}",
          input.ty
        ))
        .help("Give the receiver a type such as `User?` or use ordinary member access.")
    })?;
    let missing = self.option_missing(input.reg, &payload);
    let dest = self.new_reg();
    let (present, result) = self.region(|b| {
      let reg = b.option_payload(input.reg, &payload);
      let name = access.span.at(SAFE_RECEIVER.to_string());
      b.bind(&name, Value { reg, ty: payload }, false);
      let hint = expected.filter(|ty| ty.present_members().is_some());
      let value = b.expr(access, hint)?;
      let op = b.option_some(value.reg, &value.ty);
      b.emit(Inst::Set(dest, op));
      Ok(value.ty)
    })?;
    let (absent, ()) = self.scoped(|b| {
      let op = b.option_none(&result);
      b.emit(Inst::Set(dest, op));
    });
    self.emit(Inst::If(missing, absent, present));
    Ok(Value {
      reg: dest,
      ty: Ty::option(result),
    })
  }

  pub(super) fn failure_test(&mut self, reg: Reg, ty: &Outcome<'_>) -> Reg {
    if ty.error.is_some() {
      self.hints.record(reg, &ty.with_success(ty.success.clone()));
      self.op(Op::ResultTag(reg))
    } else {
      self.option_missing(reg, &ty.success)
    }
  }

  pub(super) fn success_payload(&mut self, reg: Reg, ty: &Outcome<'_>) -> Reg {
    if ty.error.is_some() {
      self.op(Op::Field(reg, 1))
    } else {
      self.option_payload(reg, &ty.success)
    }
  }

  pub(super) fn value_layout(&mut self, ty: &Ty) -> Reg {
    let count = match ty {
      Ty::Param(slot) => return self.parameter_layout(*slot),
      Ty::NoneType => 0,
      Ty::PyObject => PY_OBJECT,
      Ty::Union(members) => match ty.present_members() {
        Some([Ty::Param(slot)]) => {
          let layout = self.parameter_layout(*slot);
          return self.absence_tag(layout);
        }
        Some(present) => present.len() as i32,
        None => members.len() as i32,
      },
      _ => PLAIN,
    };
    self.op(Op::Int(count))
  }

  fn plain_payload(&mut self, layout: Reg) -> Reg {
    let zero = self.op(Op::Int(0));
    self.op(Op::Binary(Binary::Lt, layout, zero))
  }

  fn absence_tag(&mut self, layout: Reg) -> Reg {
    let plain = self.plain_payload(layout);
    let tag = self.op(Op::Copy(layout));
    self.emit(Inst::If(plain, vec![Inst::Set(tag, Op::Int(1))], vec![]));
    tag
  }

  pub(super) fn option_some(&mut self, item: Reg, ty: &Ty) -> Op {
    match ty {
      Ty::NoneType | Ty::Union(_) => Op::Copy(item),
      Ty::PyObject => self.python_option(item),
      Ty::Param(slot) => {
        let layout = self.parameter_layout(*slot);
        let plain = self.plain_payload(layout);
        let result = self.op(Op::Copy(item));
        let zero = self.op(Op::Int(0));
        let pack = vec![Inst::Set(result, Op::Pack(vec![zero, item]))];
        let wrap = if self.env.scopes.python_imports.is_some() {
          let object = self.op(Op::Int(PY_OBJECT));
          let dynamic = self.op(Op::Binary(Binary::Eq, layout, object));
          vec![Inst::If(
            dynamic,
            vec![Inst::Set(result, self.python_option(item))],
            pack,
          )]
        } else {
          pack
        };
        self.emit(Inst::If(plain, wrap, vec![]));
        Op::Copy(result)
      }
      _ => Op::Pack(vec![self.op(Op::Int(0)), item]),
    }
  }

  fn python_option(&self, item: Reg) -> Op {
    Op::Python(Box::new(PythonOp::Checked {
      value: item,
      ty: Ty::option(Ty::PyObject),
      message: "expected a Python object or None".into(),
    }))
  }

  pub(super) fn option_none(&mut self, ty: &Ty) -> Op {
    if *ty == Ty::NoneType {
      return Op::Unit;
    }
    if let Some(present) = ty.present_type() {
      return self.option_none(&present);
    }
    let unit = self.op(Op::Unit);
    let tag = match ty {
      Ty::Param(_) => {
        let layout = self.value_layout(ty);
        let tag = self.absence_tag(layout);
        let result = self.op(Op::Unit);
        self.emit(Inst::If(
          tag,
          vec![Inst::Set(result, Op::Pack(vec![tag, unit]))],
          vec![],
        ));
        return Op::Copy(result);
      }
      Ty::Union(members) => self.op(Op::Int(members.len() as i32)),
      _ => self.op(Op::Int(1)),
    };
    Op::Pack(vec![tag, unit])
  }

  pub(super) fn option_missing(&mut self, source: Reg, ty: &Ty) -> Reg {
    match ty {
      Ty::NoneType => self.op(Op::Bool(true)),
      Ty::Param(slot) => {
        let layout = self.parameter_layout(*slot);
        let tag = self.absence_tag(layout);
        let missing = self.op(Op::Bool(true));
        let actual = self.new_reg();
        self.emit(Inst::If(
          tag,
          vec![
            Inst::Set(actual, Op::Field(source, 0)),
            Inst::Set(missing, Op::Binary(Binary::Eq, actual, tag)),
          ],
          vec![],
        ));
        missing
      }
      Ty::Union(members) => {
        let tag = self.op(Op::Int(members.len() as i32));
        let actual = self.op(Op::Field(source, 0));
        self.op(Op::Binary(Binary::Eq, actual, tag))
      }
      _ => self.op(Op::Field(source, 0)),
    }
  }

  pub(super) fn option_payload(&mut self, source: Reg, ty: &Ty) -> Reg {
    match ty {
      Ty::NoneType | Ty::Union(_) => source,
      Ty::Param(slot) => {
        let layout = self.parameter_layout(*slot);
        let plain = self.plain_payload(layout);
        let value = self.op(Op::Copy(source));
        self.emit(Inst::If(
          plain,
          vec![Inst::Set(value, Op::Field(source, 1))],
          vec![],
        ));
        value
      }
      _ => self.op(Op::Field(source, 1)),
    }
  }
}
