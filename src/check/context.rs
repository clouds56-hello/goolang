//! Select type hints before lowering an expression. The enclosing expression
//! still checks and injects the complete value against its original type.

use super::*;
use crate::types::{Substitution, infer};

#[derive(Clone, Copy)]
pub(super) enum Column {
  Key,
  Value,
}

/// Only a complete type can constrain an arbitrary expression. Partial
/// hints reach callbacks, dictionaries, tuples and lists on result paths.
/// A direct split index or partition field can also supply the shape of
/// its container without constraining a user function of the same name.
#[derive(Clone, Copy)]
pub(super) enum Hint<'a> {
  Value(Option<&'a Ty>),
  Shape(&'a Ty),
  Octet,
  Callback(&'a [Option<Ty>], Option<&'a Ty>),
  Column(Column, &'a Ty),
}

impl<'a> Hint<'a> {
  pub(super) fn known(self) -> Option<&'a Ty> {
    match self {
      Self::Value(ty) => ty,
      Self::Octet | Self::Shape(_) | Self::Callback(..) | Self::Column(..) => None,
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
      (Self::Value(Some(_)), _) | (_, None) => self,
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
    Ty::Union(members) => {
      let mut matches = members.iter().filter_map(select);
      let first = matches.next()?;
      matches.next().is_none().then_some(first)
    }
    ty => select(ty),
  }
}

// A constructor or a single declared function can infer parameters by
// matching its whole result. Discard every partial or ambiguous match.
pub(super) fn result_bindings(template: &Ty, expected: Option<&Ty>) -> Substitution {
  if expected.is_none() || !template.has_param() {
    return Substitution::new();
  }
  unique(expected, |hint| {
    let mut bindings = Substitution::new();
    (*hint != Ty::Never && infer(template, hint, &mut bindings)).then_some(bindings)
  })
  .unwrap_or_default()
}

pub(super) fn literal<'a>(expr: &ExprKind, expected: Option<&'a Ty>) -> Option<&'a Ty> {
  use ExprKind as E;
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
      if block.stmts.is_empty() && block.tail.is_none() && !members.contains(&Ty::Unit) =>
    {
      Form::Dict
    }
    _ => return expected,
  };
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
    Ty::Enum(key, params) if optional && key.as_str() == "Option" => params.first(),
    Ty::List(elem) if !optional => Some(elem.as_ref()),
    _ => None,
  })
}

// A collected Option<[T]> or Result<[T], E> supplies the expected type
// Option<T> or Result<T, E> for one input or one converter result.
pub(super) fn collected_item(expected: Option<&Ty>) -> Option<Ty> {
  unique(expected, |ty| {
    let outcome = ty.outcome()?;
    let Ty::List(elem) = outcome.success else {
      return None;
    };
    Some(outcome.with_success((**elem).clone()))
  })
}
