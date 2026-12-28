//! Binary operations can take context from a result or a peer operand.
//! Check the stronger operand first, but emit both in the written order.

use super::*;
use std::cmp::Ordering;

// Ordered by how much context an expression can use. A literal container
// inherits the needs of its elements. A named value can therefore supply
// a type to either `[b"x"]` or a whole list of mixed union members.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Form {
  Typed,
  Call,
  Aggregate,
  Literal,
  Incomplete,
}

impl related::Preview<'_, '_, '_> {
  fn form(&mut self, expr: &Expr, keyed: bool) -> Form {
    use ExprKind as E;
    match &expr.value {
      E::Binary(Binary::BitOr | Binary::BitAnd | Binary::BitXor | Binary::Sub, a, b) if keyed => {
        self.form(a, true).min(self.form(b, true))
      }
      E::Binary(Binary::Add, a, b) if self.builder.tuple_literal_width(expr).is_some() => {
        self.form(a, false).max(self.form(b, false))
      }
      E::Binary(Binary::Add, a, b) if list_ops::list_form(expr) => {
        self.form(a, false).min(self.form(b, false))
      }
      E::Binary(Binary::Mul, a, b) if self.builder.tuple_literal_width(expr).is_some() => {
        self.form(self.builder.static_product(a, b).unwrap().0, false)
      }
      E::Binary(Binary::Mul, a, b) if list_ops::list_form(expr) => {
        self.form(if list_ops::list_form(a) { a } else { b }, false)
      }
      E::Block(block)
        if let Some(tail) = &block.tail
          && (keyed || list_ops::list_form(tail)) =>
      {
        self.form(tail, keyed)
      }
      E::If(_, yes, Some(no)) if keyed || list_ops::list_form(expr) => yes
        .tail
        .as_deref()
        .map(|item| self.form(item, keyed))
        .unwrap_or(Form::Incomplete)
        .min(self.form(no, keyed)),
      E::Match(_, arms) if keyed || list_ops::list_form(expr) => arms
        .iter()
        .map(|arm| self.form(&arm.body, keyed))
        .min()
        .unwrap_or(Form::Incomplete),
      E::Lambda(params, _) if params.iter().any(|(_, ty)| ty.is_none()) => Form::Incomplete,
      E::List(items) if items.is_empty() => Form::Incomplete,
      E::List(items) | E::Set(items) | E::Tuple(items) => items
        .iter()
        .map(|item| self.form(item, false))
        .max()
        .unwrap_or(Form::Typed)
        .max(Form::Aggregate),
      E::Dict(entries) => entries
        .iter()
        .map(|(key, val)| self.form(key, false).max(self.form(val, false)))
        .max()
        .unwrap_or(Form::Incomplete)
        .max(Form::Aggregate),
      E::Block(block) if block.stmts.is_empty() && block.tail.is_none() => Form::Incomplete,
      E::Variant(path, _) if self.builder.open_types(&path.args) => Form::Incomplete,
      E::Call(f, args)
        if args.is_empty()
          && f.value.call_name().is_some_and(|call| {
            call.prefix.is_none()
              && matches!(
                self
                  .builder
                  .env
                  .scopes
                  .operation(&call.name.value, call.name.span),
                "list" | "set" | "frozenset" | "dict"
              )
          }) =>
      {
        Form::Incomplete
      }
      E::Call(f, _) if matches!(&f.value, E::Variant(path, _) if self.builder.open_types(&path.args)) => {
        Form::Literal
      }
      E::Loop(..) if self.missing_result(expr) => Form::Incomplete,
      E::Loop(head, block) => {
        // A result from a typed local can supply context to the other
        // operand. A literal result can instead take context from it.
        let mut best = None;
        self.visit_exits(head, block, None, &mut |preview, value, _| {
          let form = value.map_or(Form::Typed, |e| preview.form(e, keyed));
          best = Some(best.unwrap_or(Form::Incomplete).min(form));
          best != Some(Form::Typed)
        });
        best.unwrap_or(Form::Literal)
      }
      E::Record(path, ..) if self.builder.open_types(&path.args) => Form::Literal,
      E::Comprehension(..) | E::Int(_) | E::Literal(Constant::Bytes(_)) => Form::Literal,
      // A generic result may need more context than a literal.
      E::Call(..) | E::NamedCall(..) if self.missing_result(expr) => Form::Incomplete,
      // An argument of an unspecialized call may still accept
      // context through the result of a generic function.
      E::Call(callee, args)
        if keyed
          && !matches!(callee.value, E::Specialize(..))
          && (!args.is_empty()
            || matches!(callee.value, E::Field(..) | E::Selector(Some(_), _))) =>
      {
        Form::Call
      }
      E::NamedCall(..) if keyed => Form::Call,
      _ => Form::Typed,
    }
  }

  pub(super) fn priority(&mut self, left: &Expr, right: &Expr) -> std::cmp::Ordering {
    self.form(left, false).cmp(&self.form(right, false))
  }
}

enum Source<'a> {
  Result(&'a Ty),
  Combined(Ty),
  Left,
  Right,
  Neither,
}

impl related::Preview<'_, '_, '_> {
  pub(super) fn literal_set(&mut self, expr: &Expr) -> bool {
    use ExprKind as E;
    match &expr.value {
      E::Set(_) => true,
      E::Comprehension(output, _) => matches!(&**output, Projection::Set(_)),
      E::Loop(head, block) => {
        self.visit_exits(head, block, None, &mut |preview, value, _| {
          value.is_some_and(|e| preview.literal_set(e))
        }) == Some(true)
      }
      _ => false,
    }
  }

  fn operands<'a>(
    &mut self,
    op: Binary,
    left: &Expr,
    right: &Expr,
    expected: Option<&'a Ty>,
  ) -> Source<'a> {
    use Binary::*;
    let first = self.collection_shape(left);
    let second = if matches!(first, None | Some(Ty::Never | Ty::Set(..) | Ty::Dict(..))) {
      self.collection_shape(right)
    } else {
      None
    };
    let shape = first
      .as_ref()
      .filter(|t| **t != Ty::Never)
      .or(second.as_ref());
    let keyed = matches!(shape, Some(Ty::Set(..) | Ty::Dict(..)));
    if keyed && matches!(op, BitOr | BitAnd | BitXor | Sub) {
      let target = context::unique(expected, |ty| match (shape?, ty) {
        (Ty::Dict(..), Ty::Dict(..)) if op == BitOr => Some(ty),
        (Ty::Set(..), Ty::Set(..)) => Some(ty),
        _ => None,
      });
      if let Some(ty) = target {
        return Source::Result(ty);
      }
      // A call with a known set kind can distinguish set<T> from
      // frozenset<U> in a result union. A bare literal can be either.
      if matches!(left.value, ExprKind::Call(..) | ExprKind::NamedCall(..))
        && let Some(Ty::Set(_, kind)) = &first
        && let Some(ty) = context::unique(expected, |ty| {
          matches!(ty, Ty::Set(_, k) if kind == k).then_some(ty)
        })
      {
        return Source::Result(ty);
      }
    }
    if !keyed && !matches!(op, Eq | Ne) {
      return Source::Neither;
    }
    match (&first, &second) {
      (Some(Ty::Set(a, _)), Some(Ty::Set(b, _))) => match (&**a, &**b) {
        (Ty::I32, Ty::Int) => return Source::Right,
        (Ty::Int, Ty::I32) => return Source::Left,
        _ => {}
      },
      // Each dictionary can supply a different part of the type,
      // as in `{1n: []} | {2: [3n]}`. Never pass a partial type on.
      (Some(a @ Ty::Dict(..)), Some(b @ Ty::Dict(..)))
        if a != b
          && let Some(both) = self.combined_dictionary(a, b) =>
      {
        if both == *a {
          return Source::Left;
        }
        if both == *b {
          return Source::Right;
        }
        return Source::Combined(both);
      }
      _ => {}
    }
    let order = self.form(left, keyed).cmp(&self.form(right, keyed));
    match order {
      Ordering::Greater => Source::Right,
      Ordering::Less => Source::Left,
      Ordering::Equal => Source::Neither,
    }
  }
}

impl Builder<'_, '_> {
  pub(super) fn paired_expr(
    &mut self,
    op: Binary,
    left: &Expr,
    right: &Expr,
    hint: Hint<'_>,
    span: Span,
  ) -> Result<Value> {
    let expected = hint.known();
    // keys() or values() can know just one column. Send it to the
    // first checked dictionary. Its actual type then guides its peer.
    let column = match (op, hint) {
      (Binary::BitOr, Hint::Column(..)) => hint,
      _ => Hint::Value(None),
    };
    let source = related::Preview::new(self).operands(op, left, right, expected);
    if matches!(source, Source::Right) {
      return self.operands_from_right(op, left, right, column, span);
    }
    let first = match source {
      Source::Result(ty) => Some(ty),
      Source::Combined(ref ty) => Some(ty),
      _ => operand_hint(left, expected),
    };
    let a = if matches!(op, Binary::Eq | Binary::Ne) && !matches!(source, Source::Combined(_)) {
      self.expr(left, None)?
    } else {
      self.lower_expr(left, column.or(first), false)?
    };
    if let Some(role) = op.operator_role()
      && let Some(method) = self.env.operator(&a.ty, role, span)?
    {
      return method.call(self, &a, right);
    }
    let b = if !matches!(source, Source::Neither) || a.ty.key_hint().is_some() || a.ty.is_python() {
      self.peer_operand(op, right, &a.ty)?
    } else if matches!(op, Binary::Eq | Binary::Ne) {
      self.expr(right, None)?
    } else {
      self.lower_expr(right, Hint::Value(operand_hint(right, expected)), false)?
    };
    self.paired_values(op, a, b, span)
  }

  // Defer the instructions, so evaluation still proceeds left to right.
  pub(super) fn operands_from_right(
    &mut self,
    op: Binary,
    left: &Expr,
    right: &Expr,
    hint: Hint<'_>,
    span: Span,
  ) -> Result<Value> {
    let (code, b) = self.region(|builder| builder.expr_at(right, hint, false))?;
    let a = self.peer_operand(op, left, &b.ty)?;
    self.code.extend(code);
    self.paired_values(op, a, b, span)
  }

  // Dispatch explicit comparisons here. Compiler-generated comparisons
  // (e.g. structured equality) still need a static boolean operation.
  fn paired_values(&mut self, op: Binary, a: Value, b: Value, span: Span) -> Result<Value> {
    if let Some(role) = op.operator_role()
      && let Some(method) = self.env.operator(&a.ty, role, span)?
    {
      return method.pair(self, &a, b);
    }
    if op.is_comparison() && (a.ty.is_python() || b.ty.is_python()) {
      return self.python_binary(op, a, b, span);
    }
    self.binary(op, a, b, span)
  }

  fn peer_operand(&mut self, op: Binary, expr: &Expr, other: &Ty) -> Result<Value> {
    if other.is_python() && python::is_container_literal(expr) {
      return self.python_argument_literal(expr);
    }
    if matches!(op, Binary::Eq | Binary::Ne) {
      return self.equality_operand(expr, other);
    }
    if matches!(other, Ty::Set(..)) {
      return self.set_operand(expr, other);
    }
    let hint = matches!(other, Ty::Dict(..)).then_some(other);
    self.lower_expr(expr, Hint::Value(hint), false)
  }

  pub(super) fn equality_operand(&mut self, expr: &Expr, other: &Ty) -> Result<Value> {
    if matches!(other, Ty::Set(..)) && !related::Preview::new(self).literal_set(expr) {
      return self.set_operand(expr, other);
    }
    let hint = matches!(
      other,
      Ty::List(_)
        | Ty::Set(..)
        | Ty::Dict(..)
        | Ty::Tuple(_)
        | Ty::Enum(..)
        | Ty::Struct(..)
        | Ty::Union(_)
    )
    .then_some(other);
    let hint = context::literal(&expr.value, hint);
    self.lower_expr(expr, Hint::Value(hint), false)
  }

  pub(super) fn set_operand(&mut self, expr: &Expr, other: &Ty) -> Result<Value> {
    let hint = match (related::Preview::new(self).collection_shape(expr), other) {
      // A peer can fill a hole or widen a literal integer. Compare
      // incompatible concrete key types as whole operands.
      (Some(Ty::Set(found, frozen)), Ty::Set(item, _))
        if found == *item || *found == Ty::Never || (*found == Ty::I32 && **item == Ty::Int) =>
      {
        Some(Ty::Set(item.clone(), frozen))
      }
      _ => None,
    };
    self.lower_expr(expr, Hint::Value(hint.as_ref()), false)
  }
}
