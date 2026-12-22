//! Keep nominal types through checking. Construction and projection
//! use the payload union directly, without an enclosing enum record.

use super::*;

pub(super) fn literal(expr: &ExprKind) -> bool {
  use ExprKind as E;
  match expr {
    E::Int(_)
    | E::Unary(..)
    | E::Binary(..)
    | E::Tuple(_)
    | E::Lambda(..)
    | E::List(_)
    | E::Dict(_)
    | E::Set(_)
    | E::Comprehension(..)
    | E::Record(..) => true,
    E::Block(body) => body.stmts.is_empty() && body.tail.is_none(),
    _ => false,
  }
}

impl Builder<'_, '_> {
  pub(super) fn transparent_value(
    &mut self,
    payload: Value,
    target: &Ty,
    repr: &Ty,
    span: Span,
  ) -> Result<Value> {
    let value = self.coerce(payload, Some(repr), span)?;
    if value.ty == Ty::Never {
      return Ok(value);
    }
    Ok(Value {
      ty: target.clone(),
      ..value
    })
  }

  pub(super) fn transparent_case(&mut self, input: Reg, projection: usize) -> Reg {
    let tags = &self.env.transparent.tags[projection];
    if tags.is_empty() {
      return self.op(Op::Bool(true));
    }
    let tag = self.op(Op::Field(input, 0));
    let mut tests = tags.iter().map(|&index| index as i32);
    let first = self.op(Op::Int(tests.next().unwrap()));
    let mut active = self.op(Op::Binary(Binary::Eq, tag, first));
    for index in tests {
      let index = self.op(Op::Int(index));
      let matches = self.op(Op::Binary(Binary::Eq, tag, index));
      active = self.op(Op::Binary(Binary::BitOr, active, matches));
    }
    active
  }

  pub(super) fn transparent_payload(&mut self, input: Reg, projection: usize) -> Reg {
    match self.env.transparent.tags[projection].as_slice() {
      [] => input,
      [_] => self.op(Op::Field(input, 1)),
      tags => {
        // A field can itself be a union. The enclosing membership
        // test established that only this subset of tags can occur.
        let changes = tags
          .iter()
          .enumerate()
          .filter_map(|(new, &old)| (old != new).then_some((old, new)));
        self.remap_tags(input, changes)
      }
    }
  }
}
