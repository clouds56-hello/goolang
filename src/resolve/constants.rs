use super::*;
use crate::syntax::Binary::*;

#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
pub enum Constant {
  Int(i32),
  Bool(bool),
  Str(String),
}

impl Constant {
  pub fn ty(&self) -> Ty {
    match self {
      Self::Int(_) => Ty::I32,
      Self::Bool(_) => Ty::Bool,
      Self::Str(_) => Ty::Str,
    }
  }
}

type Definitions<'a> = BTreeMap<&'a str, (Ty, &'a Expr)>;

// A handful of declarations can otherwise double a string at every step.
const MAX_TEXT: usize = 16 * 1024 * 1024;

pub(super) fn evaluate(defs: Definitions<'_>) -> Result<BTreeMap<String, Constant>> {
  let mut dependencies = order::Dependencies::default();
  for (name, (_, expr)) in &defs {
    dependencies.constant(name, expr);
  }
  let mut evaluator = Evaluator::default();
  let mut total_bytes = 0;
  for name in dependencies.ordered("constant")? {
    let (ty, expr) = &defs[name];
    let value = evaluator.expression(expr, true)?;
    if value.ty() != *ty {
      return Err(
        expr
          .span
          .error(format!("expected {ty}, found {}", value.ty())),
      );
    }
    if let Constant::Str(text) = &value {
      total_bytes += text.len();
      if total_bytes > 4 * MAX_TEXT {
        return Err(expr.span.error("package string constants exceed 64 MiB"));
      }
    }
    evaluator.values.insert(name.to_owned(), value);
  }
  Ok(evaluator.values)
}

#[derive(Default)]
struct Evaluator {
  values: BTreeMap<String, Constant>,
}

impl Evaluator {
  // A short-circuited operand must still type-check. Its arithmetic cannot trap.
  fn expression(&self, expr: &Expr, live: bool) -> Result<Constant> {
    use Constant::*;
    use ExprKind as E;
    let error = || expr.span.error("invalid operands in constant expression");
    Ok(match &expr.value {
      E::Int(n) => {
        Int(i32::try_from(*n).map_err(|_| expr.span.error("integer outside the i32 range"))?)
      }
      E::Str(s) if s.len() > MAX_TEXT => {
        return Err(expr.span.error("string constant exceeds 16 MiB"));
      }
      E::Str(s) => Str(s.clone()),
      E::Bool(b) => Bool(*b),
      E::Var(name) => self.values.get(&name.value).cloned().ok_or_else(|| {
        expr
          .span
          .error(format!("unknown constant `{}`", name.value))
      })?,
      E::Unary(Unary::Neg, e) if matches!(e.value, E::Int(2147483648)) => Int(i32::MIN),
      E::Unary(op, e) => match (op, self.expression(e, live)?) {
        (Unary::Neg, Int(i)) => Int(i.wrapping_neg()),
        (Unary::BitNot, Int(i)) => Int(!i),
        (Unary::Not, Bool(b)) => Bool(!b),
        _ => return Err(error()),
      },
      E::Binary(op, lhs, rhs) => {
        let a = self.expression(lhs, live)?;
        let skip = matches!((op, &a), (And, Bool(false)) | (Or, Bool(true)));
        let b = self.expression(rhs, live && !skip)?;
        match (op, a, b) {
          (Eq, a, b) if a.ty() == b.ty() => Bool(a == b),
          (Ne, a, b) if a.ty() == b.ty() => Bool(a != b),
          (Add, Str(a), Str(b)) => {
            if a.len() + b.len() > MAX_TEXT {
              return Err(expr.span.error("string constant exceeds 16 MiB"));
            }
            Str(a + &b)
          }
          (And, Bool(a), Bool(b)) => Bool(a && b),
          (Or, Bool(a), Bool(b)) => Bool(a || b),
          (op, Int(a), Int(b)) => match op {
            Add => Int(a.wrapping_add(b)),
            Sub => Int(a.wrapping_sub(b)),
            Mul => Int(a.wrapping_mul(b)),
            Div | Rem if !live => Int(0),
            Div | Rem if b == 0 => {
              return Err(expr.span.error("division by zero in constant"));
            }
            Div => Int(
              a.checked_div(b)
                .ok_or_else(|| expr.span.error("division overflow in constant"))?,
            ),
            Rem => Int(a.wrapping_rem(b)),
            Shl => Int(a.wrapping_shl(b as u32)),
            Shr => Int(a.wrapping_shr(b as u32)),
            BitAnd => Int(a & b),
            BitOr => Int(a | b),
            BitXor => Int(a ^ b),
            Lt => Bool(a < b),
            Le => Bool(a <= b),
            Gt => Bool(a > b),
            Ge => Bool(a >= b),
            _ => return Err(error()),
          },
          _ => return Err(error()),
        }
      }
      _ => {
        return Err(
          expr
            .span
            .error("expected a scalar constant expression")
            .help("Use literals, constant names, and their arithmetic or logical operators."),
        );
      }
    })
  }
}
