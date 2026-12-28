//! Sequence arithmetic. Both operands have run before a size check.
//! Counts can be arbitrary-precision integers and must never wrap to i32.

use super::*;

pub(super) const MAX_LIST_EXPANSION: i32 =
  (goo_runtime::MAX_SCALAR_BYTES / size_of::<u32>()) as i32;

// List syntax can identify which side of a product accepts element
// context. Never pass the result type to a count or to scalar arithmetic.
pub(super) fn list_form(expr: &Expr) -> bool {
  use ExprKind as E;
  match &expr.value {
    E::List(_) => true,
    E::Comprehension(output, _) => matches!(&**output, Projection::List(_)),
    E::Block(block) => block.tail.as_deref().is_some_and(list_form),
    E::If(_, yes, Some(no)) => yes.tail.as_deref().is_some_and(list_form) || list_form(no),
    E::Match(_, arms) => arms.iter().any(|arm| list_form(&arm.body)),
    // Only the receiver fixes the shape of a sum. A right-hand list
    // may be an argument to a method returning a completely different
    // type. Let the preview below resolve sums with a computed prefix.
    E::Binary(Binary::Add, a, _) => list_form(a),
    E::Binary(Binary::Mul, a, b) => list_form(a) || list_form(b),
    _ => false,
  }
}

impl Builder<'_, '_> {
  pub(super) fn arithmetic(
    &mut self,
    op: Binary,
    left: &Expr,
    right: &Expr,
    hint: Hint<'_>,
    span: Span,
  ) -> Result<Value> {
    let expected = hint.known();
    if op == Binary::Add
      && let Some(sum) = self.tuple_addition(left, right, hint, span)
    {
      return sum;
    }
    if op == Binary::Mul
      && let Some(product) = self.tuple_product(left, right, hint)
    {
      return product;
    }
    let mut preview = related::Preview::new(self);
    let target = context::unique(expected, |ty| matches!(ty, Ty::List(_)).then_some(ty));
    let call = matches!(left.value, ExprKind::Call(..) | ExprKind::NamedCall(..));
    let candidate = call
      || matches!(
        left.value,
        ExprKind::Block(_)
          | ExprKind::Loop(..)
          | ExprKind::If(..)
          | ExprKind::Match(..)
          | ExprKind::Binary(Binary::Add | Binary::Mul, ..)
      );
    let left_list = (op == Binary::Add || op == Binary::Mul && target.is_some())
      && (list_form(left) || candidate && preview.returns_list(left));
    let list_result = target.filter(|_| {
      matches!(expected, Some(Ty::List(_)))
        || left_list
        || list_form(right)
        || preview.returns_list(right)
    });
    let array = primitives::byte_array_hint(expected);
    let mut evidence = None;
    let first = match op {
      Binary::Add if list_result.is_some() => list_result,
      Binary::Add if left_list => {
        let prefer_right =
          preview.priority(left, right).is_gt() || call && matches!(right.value, ExprKind::Var(_));
        if prefer_right {
          evidence = preview.known_list(right);
        }
        if evidence.is_none() {
          let scope = related::Scope::new();
          evidence = preview
            .related([left, right], |p, item| p.expr(item, Some(&scope)))
            .filter(|ty| matches!(ty, Ty::List(_)));
        }
        if evidence.is_none() && prefer_right && preview.known_list(left).is_none() {
          // A comprehension or callback can determine its type only after
          // checking. Save its instructions until the left side has run.
          let (code, b) = self.region(|b| b.expr(right, None))?;
          let hint = matches!(b.ty, Ty::List(_)).then_some(&b.ty);
          let a = self.lower_expr(left, Hint::Value(hint), false)?;
          self.code.extend(code);
          return self.binary(op, a, b, span);
        }
        evidence.as_ref()
      }
      Binary::Mul if left_list => list_result,
      Binary::Add | Binary::Mul if array && preview.returns_bytes(left) => Some(&Ty::ByteArray),
      _ => operand_hint(left, expected),
    };
    let repeat_array = op == Binary::Mul && array && preview.returns_bytes(right);
    let first_start = self.code.len();
    let a = self.lower_expr(left, Hint::Value(first), false)?;
    if let Some(role) = op.operator_role()
      && let Some(method) = self.env.operator(&a.ty, role, span)?
    {
      return method.call(self, &a, right);
    }
    let second = match (op, &a.ty) {
      (Binary::Add, Ty::List(_)) => Some(&a.ty),
      (Binary::Mul, Ty::I32 | Ty::Int) if list_result.is_some() => list_result,
      (Binary::Mul, Ty::I32 | Ty::Int) if repeat_array => Some(&Ty::ByteArray),
      _ => operand_hint(right, expected),
    };
    let second_start = self.code.len();
    let b = if a.ty.is_python() && python::is_container_literal(right) {
      self.python_argument_literal(right)?
    } else {
      self.lower_expr(right, Hint::Value(second), false)?
    };
    if op == Binary::Mul {
      match (&a.ty, &b.ty) {
        (Ty::Tuple(_), Ty::I32 | Ty::Int) => {
          return self.repeat_tuple(a, right, Some((second_start, b.reg)));
        }
        (Ty::I32 | Ty::Int, Ty::Tuple(_)) => {
          return self.repeat_tuple(b, left, Some((first_start, a.reg)));
        }
        _ => {}
      }
    }
    self.binary(op, a, b, span)
  }

  pub(super) fn repeat_list(&mut self, list: Value, count: Value, span: Span) -> Result<Value> {
    let length = self.op(Op::Length(list.reg));
    let zero = self.value(Ty::I32, Op::Int(0));
    let positive = self.binary(Binary::Gt, count.clone(), zero.clone(), span)?;
    let times = self.op(Op::Copy(zero.reg));
    let (check, ()) = self.region(|b| {
      let limit = b.op(Op::Int(MAX_LIST_EXPANSION));
      let maximum = b.value(Ty::I32, Op::Binary(Binary::Div, limit, length));
      let excessive = b.binary(Binary::Gt, count.clone(), maximum, span)?;
      b.emit(Inst::If(
        excessive.reg,
        vec![Inst::Trap("repeated list exceeds the element limit")],
        vec![],
      ));
      let n = if count.ty == Ty::Int {
        b.primitive(Operation::ToI32, count, None, span)?
      } else {
        count
      };
      b.emit(Inst::Set(times, Op::Copy(n.reg)));
      Ok(())
    })?;
    self.emit(Inst::If(
      length,
      vec![Inst::If(positive.reg, check, vec![])],
      vec![],
    ));
    Ok(self.value(list.ty, Op::ListRepeat(list.reg, times)))
  }
}
