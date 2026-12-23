//! Keep real numbers in registers throughout a scalar leaf function.
//! A slot may hold different types at disjoint points in the program.
//! Store its bits in a uint64_t and let LLVM promote and type each use.
//! Integer writes still truncate to 32 bits. Only the ABI boxes floats.
use super::*;
use goo_runtime::{Kind, Operation, Primitive, Scalar};

pub(super) fn eligible(f: &Function) -> bool {
  fn scalar(ty: &Ty) -> bool {
    matches!(ty, Ty::Float | Ty::Bool | Ty::I32 | Ty::NoneType)
  }
  fn supported(block: &[Inst]) -> bool {
    block.iter().all(|inst| match inst {
      Inst::Set(_, op) => expression(op).is_some(),
      Inst::If(_, yes, no) => supported(yes) && supported(no),
      Inst::Loop(body) => supported(body),
      Inst::With(..)
      | Inst::Catch { .. }
      | Inst::Finally(..)
      | Inst::Push(..)
      | Inst::PushByte(..)
      | Inst::PushBuffer(..)
      | Inst::Write(_) => false,
      _ => true,
    })
  }
  f.locals <= 4096
    && scalar(&f.result)
    && f.params.iter().all(scalar)
    && (f.result == Ty::Float || f.params.contains(&Ty::Float))
    && supported(&f.body)
}

pub(super) fn expression(op: &Op) -> Option<String> {
  match op {
    Op::Scalar(Scalar::Float(bits)) => Some(format!("{bits}ull")),
    Op::Copy(r) => Some(format!("r[{r}]")),
    Op::Apply(p, a, b) => primitive(*p, *a, *b),
    Op::Int(_) | Op::Unit | Op::Bool(_) | Op::Binary(..) | Op::Unary(..) => {
      Some(format!("(W)({})", ops::expression(op, false)))
    }
    _ => None,
  }
}

fn real(kind: Kind, r: Reg) -> Option<String> {
  match kind {
    Kind::Float => Some(format!("real(r[{r}])")),
    Kind::I32 | Kind::Bool => Some(format!("(double)(int32_t)r[{r}]")),
    _ => None,
  }
}

fn primitive(p: Primitive, a: Reg, b: Option<Reg>) -> Option<String> {
  use Operation::*;
  let x = real(p.lhs, a)?;
  let result = p.result()?;
  let value = match p.op {
    ToFloat => x,
    ToBool => format!("({x} != 0.0)"),
    Neg => format!("-{x}"),
    Abs => format!("fabs({x})"),
    _ => {
      let y = real(p.rhs?, b?)?;
      match p.op {
        Div => format!("divide_real({x}, {y})"),
        Add => format!("{x} + {y}"),
        Sub => format!("{x} - {y}"),
        Mul => format!("{x} * {y}"),
        Eq => format!("{x} == {y}"),
        Ne => format!("{x} != {y}"),
        Lt => format!("{x} < {y}"),
        Le => format!("{x} <= {y}"),
        Gt => format!("{x} > {y}"),
        Ge => format!("{x} >= {y}"),
        _ => return None,
      }
    }
  };
  match result {
    Kind::Float => Some(format!("bits({value})")),
    Kind::Bool => Some(value),
    _ => None,
  }
}
