//! Select type hints before lowering an expression. The enclosing expression
//! still checks and injects the complete value against its original type.

use super::*;
use crate::types::{Substitution, infer};

#[derive(Clone, Copy)]
pub(super) enum Column {
  Key,
  Value,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Selector {
  Index,
  Field(usize),
}

impl Selector {
  fn applies_to(self, builder: &Builder<'_, '_>, expr: &Expr) -> bool {
    use ExprKind as E;
    match &expr.value {
      E::Index(..) => true,
      E::Call(..) => self == Self::Index && builder.projects_dictionary(expr),
      E::Field(_, name) => name.value.parse::<usize>().is_ok(),
      E::Tuple(_) | E::Binary(Binary::Add | Binary::Mul, ..) => builder
        .tuple_literal_width(expr)
        .is_some_and(|width| match self {
          Self::Field(i) => i < width,
          Self::Index => width != 0,
        }),
      E::List(_) | E::Dict(_) => self == Self::Index,
      E::Comprehension(output, _) => self == Self::Index && !matches!(**output, Projection::Set(_)),
      _ => false,
    }
  }
}

/// Only a complete type can constrain an arbitrary expression. Partial
/// hints reach callbacks, dictionaries, tuples and lists on result paths.
/// A direct split index or partition field can also supply the shape of
/// its container without constraining a user function of the same name.
#[derive(Clone, Copy)]
pub(super) enum Hint<'a> {
  Value(Option<&'a Ty>),
  // A fresh Python container can check its fields independently.
  PythonLiteral(python::Literal<'a>),
  // Only a path delivering this expression to a Result return may lift
  // a success. Its arguments and intermediate bindings are ordinary values.
  Returning(&'a Ty),
  InferReturn,
  // A Goo with statement observes failure and discards any success.
  With,
  // Forward the explicit check to each value-producing path only.
  Ascribe(&'a Ty),
  Shape(&'a Ty),
  Octet,
  Callback(&'a [Option<Ty>], Option<&'a Ty>),
  Column(Column, &'a Ty),
  // One consumer supplies the type for every field of a tuple literal.
  TupleItems(&'a Ty),
  // Chain selectors on the stack until the chosen literal item is checked.
  Select(Selector, &'a Hint<'a>),
}

impl<'a> Hint<'a> {
  pub(super) fn returning(ty: Option<&'a Ty>) -> Self {
    match ty {
      Some(ty) if ty.result_parts().is_some() => Self::Returning(ty),
      _ => Self::Value(ty),
    }
  }

  pub(super) fn known(self) -> Option<&'a Ty> {
    match self {
      Self::Value(ty) => ty,
      Self::Ascribe(ty) | Self::Returning(ty) => Some(ty),
      // A dictionary lookup knows both components. Keep them together
      // through control flow, then let the producing literal type its keys.
      Self::Shape(ty @ Ty::Dict(..)) => Some(ty),
      _ => None,
    }
  }

  // Only an immediate literal (or another projection leading to one)
  // may see the consumer of an index or a numeric field. In particular,
  // a list returned by a call keeps the call's own inference rules.
  pub(super) fn selection(
    &self,
    builder: &Builder<'_, '_>,
    base: &Expr,
    selector: Selector,
  ) -> Option<Hint<'_>> {
    if !matches!(
      self,
      Self::Value(Some(_)) | Self::Callback(..) | Self::Select(..)
    ) {
      return None;
    }
    selector
      .applies_to(builder, base)
      .then_some(Hint::Select(selector, self))
  }

  pub(super) fn selected(
    self,
    builder: &Builder<'_, '_>,
    selector: Selector,
    expr: &Expr,
  ) -> Option<Self> {
    let Self::Select(wanted, next) = self else {
      return None;
    };
    if wanted != selector {
      return None;
    }
    next.for_item(builder, expr)
  }

  pub(super) fn for_item(self, builder: &Builder<'_, '_>, expr: &Expr) -> Option<Self> {
    match self {
      Self::Shape(Ty::Tuple(_)) if builder.tuple_literal_width(expr).is_some() => Some(self),
      Self::Select(step, _) => step.applies_to(builder, expr).then_some(self),
      Self::Value(Some(ty)) => {
        let ty = literal(&expr.value, Some(ty))?;
        related::SharedHints::default()
          .needs(builder, expr, ty)
          .then_some(Self::Value(Some(ty)))
      }
      Self::Callback(_, Some(result)) => related::Preview::new(builder)
        .selected_callback(expr, result)
        .then_some(self),
      Self::Callback(_, None) => Some(self),
      _ => None,
    }
  }

  // A later item can already complete an earlier literal. Follow the
  // same indexes and tuple fields on that type before replacing it.
  pub(super) fn satisfied_by(self, ty: &Ty) -> bool {
    match (self, ty) {
      (Self::Shape(Ty::Tuple(hints)), Ty::Tuple(fields)) => {
        hints.len() == fields.len()
          && hints
            .iter()
            .zip(fields)
            .all(|(hint, field)| Self::data(hint).satisfied_by(field))
      }
      (Self::Select(Selector::Index, next), Ty::List(item) | Ty::Dict(_, item)) => {
        next.satisfied_by(item)
      }
      (Self::Select(Selector::Index, next), Ty::Tuple(fields)) => {
        fields.iter().all(|field| next.satisfied_by(field))
      }
      (Self::Select(Selector::Field(i), next), Ty::Tuple(fields)) => {
        fields.get(i).is_some_and(|field| next.satisfied_by(field))
      }
      (Self::Value(Some(expected)), _) => {
        ty == expected || matches!(expected, Ty::Union(ts) if crate::types::fits_union(ty, ts))
      }
      _ => true,
    }
  }

  // Only destructure a partial type at a matching tuple, list or
  // traversal. A component can be used as a normal expected type
  // once every position in that component is known.
  pub(super) fn data(ty: &'a Ty) -> Self {
    if related::usable_hint(ty) {
      Self::Value(Some(ty))
    } else if matches!(ty, Ty::List(_) | Ty::Tuple(_)) {
      Self::Shape(ty)
    } else {
      Self::Value(None)
    }
  }

  pub(super) fn shape(self) -> Option<&'a Ty> {
    match self {
      Self::Shape(ty) => Some(ty),
      _ => self.known(),
    }
  }

  pub(super) fn dictionary(self) -> (Option<&'a Ty>, Option<&'a Ty>) {
    match self {
      Self::Value(Some(Ty::Dict(k, v))) => (Some(k), Some(v)),
      Self::Column(Column::Key, key) => (Some(key), None),
      Self::Column(Column::Value, value) => (None, Some(value)),
      _ => (None, None),
    }
  }

  /// After one branch produces a value, the others must match it.
  pub(super) fn or(self, other: Option<&'a Ty>) -> Self {
    match (self, other) {
      (
        Self::Value(Some(_))
        | Self::Ascribe(_)
        | Self::Returning(_)
        | Self::InferReturn
        | Self::With,
        _,
      )
      | (_, None) => self,
      (_, ty) => Self::Value(ty),
    }
  }
}

/// Never let the ordering of union tags pick a type. The caller can return
/// a borrowed member or the substitutions inferred from a matching template.
pub(super) fn unique<'a, T>(
  expected: Option<&'a Ty>,
  mut select: impl FnMut(&'a Ty) -> Option<T>,
) -> Option<T> {
  match expected? {
    ty @ Ty::Union(members) => {
      if ty.present_members().is_some()
        && let Some(whole) = select(ty)
      {
        return Some(whole);
      }
      let mut matches = members.iter().filter_map(select);
      let first = matches.next()?;
      matches.next().is_none().then_some(first)
    }
    ty => select(ty),
  }
}

// A constructor or a single declared function can infer parameters by
// matching its whole result. Discard every partial or ambiguous match.
pub(super) fn result_bindings(
  template: &Ty,
  expected: Option<&Ty>,
  fixed: Option<&Substitution>,
) -> Substitution {
  if expected.is_none() || !template.has_param() {
    return Substitution::new();
  }
  unique(expected, |hint| result_match(template, hint, fixed)).unwrap_or_default()
}

// Filter union alternatives before testing uniqueness. A written type
// can distinguish Result<i32, str> from Result<str, i32> even when the
// variant has no payload for the inferred slot.
pub(super) fn result_match(
  template: &Ty,
  hint: &Ty,
  fixed: Option<&Substitution>,
) -> Option<Substitution> {
  let mut bindings = Substitution::new();
  if *hint == Ty::Never {
    return None;
  }
  if !infer(template, hint, &mut bindings) {
    // A result alias can fix one field more narrowly than the
    // enclosing return. Still infer the other field from that return.
    let (ok, err) = template.result_parts()?;
    let (success, error) = hint.result_parts()?;
    bindings.clear();
    for (field, expected) in [(ok, success), (err, error)] {
      if !field.has_param()
        && matches!(expected, Ty::Union(ts) if crate::types::fits_union(field, ts))
      {
        continue;
      }
      if !infer(field, expected, &mut bindings) {
        return None;
      }
    }
  }
  if let Some(fixed) = fixed
    && bindings
      .iter()
      .any(|(i, ty)| fixed.get(i).is_some_and(|t| t != ty))
  {
    return None;
  }
  Some(bindings)
}

// A nested list or a scalar literal can rule out a sibling list shape.
// Do not evaluate expressions, retry conversions or rank matching members.
fn literal_fits(expr: &ExprKind, expected: &Ty) -> bool {
  use ExprKind as E;
  if let Ty::Union(members) = expected {
    return members.iter().any(|ty| literal_fits(expr, ty));
  }
  if expected.is_python() || matches!(expected, Ty::Param(_) | Ty::Enum(..) | Ty::Interface(..)) {
    return true;
  }
  match expr {
    E::List(items) => matches!(expected, Ty::List(item)
      if items.iter().all(|e| literal_fits(&e.value, item))),
    E::Tuple(items) => matches!(expected, Ty::Tuple(fields)
      if fields.len() == items.len() && items.iter().zip(fields).all(|(e,t)| literal_fits(&e.value, t))),
    E::Int(_) => matches!(expected, Ty::I32 | Ty::Int),
    E::Bool(_) => *expected == Ty::Bool,
    E::Str(_) => *expected == Ty::Str,
    E::Literal(Constant::Bytes(_)) => matches!(expected, Ty::Bytes | Ty::ByteArray),
    E::Literal(c) => Ty::from(c.kind()) == *expected,
    E::Unary(Unary::Neg, x) => literal_fits(&x.value, expected),
    _ => true,
  }
}

pub(super) fn literal<'a>(expr: &ExprKind, expected: Option<&'a Ty>) -> Option<&'a Ty> {
  use ExprKind as E;
  // Box each possible result separately. The omitted type must never
  // bind a generic parameter or constrain a container's element type.
  if expected == Some(&Ty::PythonDynamic) {
    return match expr {
      E::Block(_) | E::If(..) | E::Match(..) | E::Loop(..) => expected,
      _ => None,
    };
  }
  enum Form {
    Tuple(usize),
    Lambda(usize),
    List,
    Dict,
    Set,
  }
  let Some(Ty::Union(members)) = expected else {
    return expected;
  };
  let form = match expr {
    E::Tuple(fields) => Form::Tuple(fields.len()),
    E::Binary(Binary::Add, ..) => match tuple_ops::pack_width(expr) {
      Some(width) => Form::Tuple(width),
      None => return expected,
    },
    E::Lambda(params, _) => Form::Lambda(params.len()),
    E::List(_) => Form::List,
    E::Dict(_) => Form::Dict,
    E::Set(_) => Form::Set,
    E::Comprehension(output, _) => match &**output {
      Projection::List(_) => Form::List,
      Projection::Dict(..) => Form::Dict,
      Projection::Set(_) => Form::Set,
    },
    E::Block(block)
      if block.stmts.is_empty() && block.tail.is_none() && !members.contains(&Ty::NoneType) =>
    {
      Form::Dict
    }
    _ => return expected,
  };
  if matches!(expr, E::List(_))
    && members
      .iter()
      .filter(|ty| matches!(ty, Ty::List(_)))
      .nth(1)
      .is_some()
  {
    return unique(expected, |ty| {
      (matches!(ty, Ty::List(_)) && literal_fits(expr, ty)).then_some(ty)
    });
  }
  unique(expected, |ty| match (&form, ty) {
    (Form::Tuple(n), Ty::Tuple(fields)) | (Form::Lambda(n), Ty::Function(fields, _))
      if *n == fields.len() =>
    {
      Some(ty)
    }
    (Form::List, Ty::List(_)) | (Form::Dict, Ty::Dict(..)) | (Form::Set, Ty::Set(..)) => Some(ty),
    _ => None,
  })
}

// A consumer that returns one optional item or a list can provide
// context to a literal input without coercing other iterables.
pub(super) fn iterable_element(expected: Option<&Ty>, optional: bool) -> Option<&Ty> {
  unique(expected, |ty| match ty {
    Ty::Union(_) if optional => match ty.present_members()? {
      [elem] => Some(elem),
      _ => None,
    },
    Ty::List(elem) if !optional => Some(elem.as_ref()),
    _ => None,
  })
}

// Each result list supplies one field of the input row. Keep the
// row shape intact so zip can pass a separate hint to every source.
pub(super) fn unzip_row(expected: Option<&Ty>) -> Option<Ty> {
  unique(expected, |ty| {
    let Ty::Tuple(columns) = ty else { return None };
    let fields = columns
      .iter()
      .map(|column| match column {
        Ty::List(item) => Some((**item).clone()),
        _ => None,
      })
      .collect::<Option<_>>()?;
    Some(Ty::Tuple(fields))
  })
}

// A collected Option<[T]> or Result<[T], E> supplies the expected type
// Option<T> or Result<T, E> for one input or one converter result.
pub(super) fn collected_item(expected: Option<&Ty>) -> Option<Ty> {
  unique(expected, |ty| {
    let outcome = ty.outcome()?;
    let Ty::List(elem) = &outcome.success else {
      return None;
    };
    Some(outcome.with_success((**elem).clone()))
  })
}
