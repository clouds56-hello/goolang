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
    E::Binary(Binary::Add | Binary::Mul, a, b) => list_form(a) || list_form(b),
    _ => false,
  }
}

impl related::Preview<'_, '_, '_> {
  // Only a byte literal in a result position can change kind. A suffix
  // is independent of the left type and a count keeps its own context.
  fn byte_result(&mut self, expr: &Expr) -> bool {
    use ExprKind as E;
    match &expr.value {
      E::Literal(Constant::Bytes(_)) => true,
      // An ordinary result hint can reach the input of a generic call
      // such as keep(b"hi"). Avoid constraining a call used as a count.
      E::Call(..) | E::NamedCall(..) => self.returns_bytes(expr),
      E::Binary(Binary::Add, left, _) => self.byte_result(left),
      E::Binary(Binary::Mul, a, b) => self.byte_result(a) || self.byte_result(b),
      E::Block(block) => block.tail.as_deref().is_some_and(|e| self.byte_result(e)),
      E::If(_, yes, Some(no)) => {
        yes.tail.as_deref().is_some_and(|e| self.byte_result(e)) || self.byte_result(no)
      }
      E::Match(_, arms) => arms.iter().any(|arm| self.byte_result(&arm.body)),
      E::Loop(head, block) => {
        self.visit_exits(head, block, None, &mut |p, value, _| {
          !value.is_some_and(|e| p.byte_result(e))
        }) == Some(false)
      }
      _ => false,
    }
  }
}

impl Builder<'_, '_> {
  pub(super) fn arithmetic(
    &mut self,
    op: Binary,
    left: &Expr,
    right: &Expr,
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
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
      Binary::Add | Binary::Mul if array && preview.byte_result(left) => Some(&Ty::ByteArray),
      _ => operand_hint(left, expected),
    };
    let repeat_array = op == Binary::Mul && array && preview.byte_result(right);
    let a = self.lower_expr(left, Hint::Value(first), false)?;
    let second = match (op, &a.ty) {
      (Binary::Add, Ty::List(_)) => Some(&a.ty),
      (Binary::Mul, Ty::I32 | Ty::Int) if list_result.is_some() => list_result,
      (Binary::Mul, Ty::I32 | Ty::Int) if repeat_array => Some(&Ty::ByteArray),
      _ => operand_hint(right, expected),
    };
    let b = self.lower_expr(right, Hint::Value(second), false)?;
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
