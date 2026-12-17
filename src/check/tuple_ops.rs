//! Adding two fixed-width tuples keeps each field's type and position.

use super::*;

// A sum of fresh tuple literals can be checked and packed as a single
// literal. A stored tuple, a call or a block ends that context. Unit
// still has zero fields and cannot participate in addition.
pub(super) fn literal_width(expr: &ExprKind) -> Option<usize> {
  match expr {
    ExprKind::Tuple(fields) => Some(fields.len()),
    ExprKind::Binary(Binary::Add, a, b) => {
      let left = literal_width(&a.value)?;
      let right = literal_width(&b.value)?;
      (left > 0 && right > 0).then_some(left + right)
    }
    _ => None,
  }
}

// Visit each run of literal fields in source order. An ordinary tuple
// needs no allocation. Leave every nested tuple inside its own field.
pub(super) fn literal_fields(expr: &Expr) -> impl Iterator<Item = &Expr> {
  let mut current = Some(expr);
  let mut rest = Vec::new();
  std::iter::from_fn(move || {
    let mut part = current.take().or_else(|| rest.pop())?;
    loop {
      match &part.value {
        ExprKind::Tuple(fields) => return Some(fields),
        ExprKind::Binary(Binary::Add, a, b) => {
          rest.push(b.as_ref());
          part = a;
        }
        _ => unreachable!("expected tuple literals"),
      }
    }
  })
  .flatten()
}

// An overloaded call is resolved independently. Until then its
// contribution to a successful addition is at least one field.
#[derive(Clone, Copy)]
pub(super) enum Width {
  Exact(usize),
  AtLeast(usize),
}

impl Width {
  pub(super) fn plus(self, other: Self) -> Self {
    use Width::*;
    match (self, other) {
      (Exact(a), Exact(b)) => Exact(a + b),
      (Exact(a) | AtLeast(a), Exact(b) | AtLeast(b)) => AtLeast(a + b),
    }
  }

  fn split(self, other: Self, width: usize) -> Option<usize> {
    use Width::*;
    match (self, other) {
      (Exact(a), Exact(b)) if width == a + b => Some(a),
      (Exact(a), AtLeast(b)) if width >= a + b => Some(a),
      (AtLeast(a), Exact(b)) if width >= a + b => Some(width - b),
      _ => None,
    }
  }
}

impl Builder<'_, '_> {
  pub(super) fn tuple_operands(
    &self,
    left: &Expr,
    right: &Expr,
    expected: Option<&Ty>,
  ) -> Option<(Ty, Ty)> {
    match expected? {
      Ty::Tuple(_) => {}
      Ty::Union(ts) if ts.iter().any(|ty| matches!(ty, Ty::Tuple(_))) => {}
      _ => return None,
    }
    // An unknown expression could exit instead of yielding a tuple.
    // Do not let that change the other operand's default type.
    let a = related::Preview::new(self).tuple_width(left)?;
    let b = related::Preview::new(self).tuple_width(right)?;
    let (fields, split) = context::unique(expected, |ty| {
      let Ty::Tuple(fields) = ty else { return None };
      Some((fields, a.split(b, fields.len())?))
    })?;
    Some((
      Ty::Tuple(fields[..split].to_vec()),
      Ty::Tuple(fields[split..].to_vec()),
    ))
  }

  pub(super) fn concat_tuples(&mut self, a: Value, b: Value, span: Span) -> Result<Value> {
    let (Ty::Tuple(mut fields), Ty::Tuple(suffix)) = (a.ty, b.ty) else {
      unreachable!("two tuple operands")
    };
    let op = Op::TupleConcat {
      left: a.reg,
      right: b.reg,
      left_width: fields.len() as u32,
      right_width: suffix.len() as u32,
    };
    fields.extend(suffix);
    let result = Ty::Tuple(fields);
    TypeSize::default().include(&result, span)?;
    Ok(self.value(result, op))
  }
}
