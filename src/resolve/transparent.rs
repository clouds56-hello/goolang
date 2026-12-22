//! Named alternatives of one union. Declaration indices identify
//! variants in patterns, while storage follows canonical union order.

use super::*;
use crate::types::{Substitution, accepts, fits_union, infer, substitute};
use std::borrow::Cow;

#[derive(Debug, Default)]
pub(crate) struct TransparentEnums {
  layouts: BTreeMap<String, Layout>,
  // One slice per variant, in the order of its payload's union members.
  // A single-variant enum uses its payload directly and needs no test.
  pub(crate) tags: Vec<Vec<usize>>,
}

#[derive(Debug)]
pub(crate) struct Layout {
  pub(crate) repr: Ty,
  pub(crate) first: usize,
}

fn members(ty: &Ty) -> &[Ty] {
  match ty {
    Ty::Union(types) => types,
    other => std::slice::from_ref(other),
  }
}

// Disjoint outer shapes such as List<T> and a named record have the
// same ordering for every specialization. An open alternative cannot
// establish that two lists will always have different item types.
fn stable_pair(a: &Ty, b: &Ty) -> bool {
  if !a.has_param() && !b.has_param() {
    return true;
  }
  match (a, b) {
    (Ty::Param(_), _) | (_, Ty::Param(_)) => false,
    (Ty::Struct(x, _), Ty::Struct(y, _))
    | (Ty::Enum(x, _), Ty::Enum(y, _))
    | (Ty::Interface(x, _), Ty::Interface(y, _)) => x != y,
    _ => std::mem::discriminant(a) != std::mem::discriminant(b),
  }
}

impl TransparentEnums {
  pub(crate) fn injection<'s, 't>(
    &'s self,
    target: &'t Ty,
    actual: &Ty,
    span: Span,
  ) -> Result<Option<(&'t Ty, Cow<'s, Ty>)>> {
    if self.layouts.is_empty() {
      return Ok(None);
    }
    let mut selected = None;
    for member in members(target) {
      if let Some(repr) = self.representation(member, span)?
        && (*repr == *actual || matches!(repr.as_ref(), Ty::Union(ts) if fits_union(actual, ts)))
      {
        if selected.is_some() {
          return Ok(None);
        }
        selected = Some((member, repr));
      }
    }
    Ok(selected)
  }

  pub(crate) fn accepts_argument(
    &self,
    formal: &Ty,
    actual: &Ty,
    bindings: &mut Substitution,
    span: Span,
  ) -> Result<bool> {
    if self.layouts.is_empty()
      || matches!((formal, actual), (Ty::Enum(f, _), Ty::Enum(a, _)) if f == a)
    {
      return Ok(accepts(formal, actual, bindings));
    }
    if !formal.has_param() {
      return Ok(
        accepts(formal, actual, bindings) || self.injection(formal, actual, span)?.is_some(),
      );
    }
    if let Some([item]) = formal.present_members()
      && self.get(item).is_some()
      && *actual != Ty::NoneType
      && actual.present_members().is_none()
    {
      return self.accepts_argument(item, actual, bindings, span);
    }
    let Some(repr) = self.representation(formal, span)? else {
      return Ok(accepts(formal, actual, bindings));
    };
    // A single field can itself be a union-valued argument for T.
    let Ty::Union(alternatives) = repr.as_ref() else {
      return Ok(infer(&repr, actual, bindings));
    };
    let mut matched = bindings.clone();
    for item in members(actual) {
      let mut next = None;
      for candidate in alternatives {
        let mut attempt = matched.clone();
        if infer(candidate, item, &mut attempt) {
          if next.is_some() {
            return Ok(false);
          }
          next = Some(attempt);
        }
      }
      let Some(found) = next else { return Ok(false) };
      matched = found;
    }
    *bindings = matched;
    Ok(true)
  }

  pub(super) fn define(
    &mut self,
    name: &Ident,
    variants: &[(Ident, Vec<Type>)],
    resolved: &[(String, Vec<Ty>)],
  ) -> Result<()> {
    let mut owners = BTreeMap::new();
    for ((variant, _), (_, fields)) in variants.iter().zip(resolved) {
      if fields.len() > 1 {
        return Err(
          variant
            .span
            .error("a transparent variant accepts at most one field")
            .help("Use one tuple field for a payload with several values."),
        );
      }
      for ty in members(fields.first().unwrap_or(&Ty::NoneType)) {
        if let Some(previous) = owners.insert(ty, variant) {
          return Err(
            variant
              .span
              .error(format!("overlapping transparent variants for {ty}"))
              .previous(previous.span)
              .help("Use disjoint payloads or remove `#[transparent]` to keep an explicit tag."),
          );
        }
      }
    }
    if variants.len() > 1 {
      let mut previous = None;
      for (&ty, &variant) in &owners {
        if let Some((other, span)) = previous
          && !stable_pair(other, ty)
        {
          return Err(
            variant
              .span
              .error(format!(
                "cannot prove transparent payloads {other} and {ty} are disjoint"
              ))
              .previous(span)
              .help("Use distinct outer types or keep an ordinary tagged enum."),
          );
        }
        previous = Some((ty, variant.span));
      }
    }
    let repr = Ty::union(owners.keys().copied().cloned().collect());
    TypeSize::default().include(&repr, name.span)?;
    let first = self.tags.len();
    for (_, fields) in resolved {
      let mut tags = Vec::new();
      if variants.len() > 1 {
        for ty in members(fields.first().unwrap_or(&Ty::NoneType)) {
          tags.push(members(&repr).binary_search(ty).unwrap());
        }
      }
      self.tags.push(tags);
    }
    self
      .layouts
      .insert(name.value.clone(), Layout { repr, first });
    Ok(())
  }

  pub(crate) fn get(&self, ty: &Ty) -> Option<&Layout> {
    let Ty::Enum(key, _) = ty else { return None };
    self.layouts.get(key.as_str())
  }

  pub(crate) fn representation(&self, ty: &Ty, span: Span) -> Result<Option<Cow<'_, Ty>>> {
    let Some(layout) = self.get(ty) else {
      return Ok(None);
    };
    let Ty::Enum(_, args) = ty else {
      unreachable!()
    };
    if args.is_empty() {
      return Ok(Some(Cow::Borrowed(&layout.repr)));
    }
    let bindings = args.iter().cloned().enumerate().collect();
    let repr = substitute(&layout.repr, &bindings, span)?
      .ok_or_else(|| span.error("unresolved transparent payload"))?;
    Ok(Some(Cow::Owned(repr)))
  }

  // A Python signature describes the objects that cross the boundary.
  // Substitute the storage type without reordering tags in an outer
  // union. In particular, Input? still has an outer absence test.
  pub(crate) fn host_type<'a>(&self, ty: &'a Ty, span: Span) -> Result<Cow<'a, Ty>> {
    if self.layouts.is_empty() || !self.contains(ty) {
      return Ok(Cow::Borrowed(ty));
    }
    let mut expanded = ty.clone();
    if !self.expand(
      &mut expanded,
      span,
      &mut TypeSize::default(),
      &mut Vec::new(),
      0,
    )? {
      // Recursive values have no finite Python conversion. Leave the
      // nominal type for the host's usual unsupported-type check. A
      // public Goo function can still be used without that conversion.
      return Ok(Cow::Borrowed(ty));
    }
    TypeSize::default().include(&expanded, span)?;
    Ok(Cow::Owned(expanded))
  }

  fn contains(&self, ty: &Ty) -> bool {
    self.get(ty).is_some() || ty.parts().any(|part| self.contains(part))
  }

  fn expand(
    &self,
    ty: &mut Ty,
    span: Span,
    size: &mut TypeSize,
    path: &mut Vec<Ty>,
    depth: usize,
  ) -> Result<bool> {
    if depth > 128 {
      return Ok(false);
    }
    if let Some(repr) = self.representation(ty, span)? {
      // Compare complete instantiations so Id<Id<int>> still unfolds.
      if path.contains(ty) {
        return Ok(false);
      }
      size.include(&repr, span)?;
      path.push(std::mem::replace(ty, repr.into_owned()));
      let finite = self.expand(ty, span, size, path, depth + 1)?;
      path.pop();
      return Ok(finite);
    }
    let (fields, last): (&mut [Ty], Option<&mut Ty>) = match ty {
      Ty::List(item) | Ty::Set(item, _) => (&mut [], Some(item)),
      Ty::Tuple(items) | Ty::Union(items) => (items, None),
      Ty::Dict(k, v) => (std::slice::from_mut(k), Some(v)),
      Ty::Function(inputs, ret) => (inputs, Some(ret)),
      Ty::Enum(key, args) if key.as_str() == "Result" => (&mut [], Some(&mut args[0])),
      _ => return Ok(true),
    };
    for part in fields.iter_mut().chain(last) {
      if !self.expand(part, span, size, path, depth + 1)? {
        return Ok(false);
      }
    }
    Ok(true)
  }
}
