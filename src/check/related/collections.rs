//! Evidence about a dictionary can come from its source expression,
//! a lookup key or a consumer that selects its keys, values or pairs.
use super::*;

pub(in crate::check) enum ProjectionHint {
  Full(Ty),
  Partial(Column, Ty),
}

impl ProjectionHint {
  pub(in crate::check) fn as_hint(&self) -> Hint<'_> {
    match self {
      Self::Full(ty) => Hint::Value(Some(ty)),
      Self::Partial(field, ty) => Hint::Column(*field, ty),
    }
  }
}

impl Preview<'_, '_, '_> {
  // Prefer evidence from known peers, including an early empty literal.
  // If an overloaded expression prevents that, keep its surrounding shape
  // without trying to predict the overloaded result.
  pub(in crate::check) fn collection_shape(&mut self, source: &Expr) -> Option<Ty> {
    let scope = Some(&Scope::new());
    self
      .expr(source, scope)
      .or_else(|| self.receiver_in(source, scope))
  }

  // Indexing an incomplete list result can supply its missing component.
  // A known width, key type or method result must retain its own type.
  pub(in crate::check) fn indexed_element(&mut self, source: &Expr, expected: &Ty) -> Option<Ty> {
    if !matches!(
      source.value,
      ExprKind::Call(..) | ExprKind::NamedCall(..) | ExprKind::Slice(..)
    ) {
      return None;
    }
    let Ty::List(mut elem) = self.collection_shape(source)? else {
      return None;
    };
    if !incomplete(&elem) {
      return None;
    }
    merge(&mut elem, expected.clone())?;
    self.valid(*elem)
  }

  // An empty dictionary can take its key from the lookup. Context
  // and a fallback can fill holes without changing known row fields.
  pub(in crate::check) fn lookup_context(
    &mut self,
    source: &Expr,
    expected: Option<&Ty>,
  ) -> LookupContext {
    use LookupContext::*;
    let Some(mut ty) = self.expr(source, Some(&Scope::new())) else {
      return Sequence;
    };
    let item = match &mut ty {
      Ty::List(item) if !incomplete(item) => return Sequence,
      Ty::List(item) => item,
      Ty::Dict(k, v) if incomplete(k) || incomplete(v) => v,
      Ty::Set(item, _) if incomplete(item) => item,
      _ => return Independent,
    };
    if let Some(hint) = expected {
      let _ = fill(item, hint.clone(), Evidence::PreferLeft);
    }
    Incomplete(ty)
  }

  // Fill only missing fields. A concrete projection can type an empty
  // dictionary, but cannot turn stored bytes into bytearray or i32 into int.
  pub(in crate::check) fn projection_hint(
    &mut self,
    source: &Expr,
    name: &str,
    expected: &Ty,
  ) -> Result<Option<ProjectionHint>> {
    let shape = self.collection_shape(source);
    let Some(ty @ Ty::Dict(k, v)) = shape.as_ref() else {
      return Ok(None);
    };
    if !incomplete(ty) {
      return Ok(None);
    }
    let mut bad_key = None;
    let selected = context::unique(Some(expected), |target| {
      let Ty::List(elem) = target else {
        return None;
      };
      self.charge(ty)?;
      self.charge(elem)?;
      let mut key = (**k).clone();
      let mut value = (**v).clone();
      match (name, elem.as_ref()) {
        ("keys", item) => merge(&mut key, item.clone())?,
        ("values", item) => merge(&mut value, item.clone())?,
        ("items", Ty::Tuple(fields)) if fields.len() == 2 => {
          merge(&mut key, fields[0].clone())?;
          merge(&mut value, fields[1].clone())?;
        }
        _ => return None,
      }
      let known_key = usable_hint(&key);
      if known_key && let Err(error) = key.key_kind(source.span) {
        bad_key = Some(error);
        return None;
      }
      match (known_key, usable_hint(&value)) {
        (true, true) => self.valid(Ty::dict(key, value)).map(ProjectionHint::Full),
        (true, false) if incomplete(k) => Some(ProjectionHint::Partial(Column::Key, key)),
        (false, true) if incomplete(v) => Some(ProjectionHint::Partial(Column::Value, value)),
        _ => None,
      }
    });
    // An invalid member of a union cannot choose the result or invalidate
    // a different member. A single invalid key has a useful diagnostic.
    if !matches!(expected, Ty::Union(_))
      && let Some(error) = bad_key
    {
      return Err(error);
    }
    Ok(selected)
  }

  pub(super) fn key_dictionary(
    &mut self,
    path: &TypePath,
    template: &Ty,
    args: &[Expr],
    locals: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    let Ty::Dict(key, item) = template else {
      return None;
    };
    let mut bound = self.builder.owner_bindings(path, template, None).ok()?;
    let span = path.name.span;
    if let Some(ty) = substitute(template, &bound, span).ok()? {
      return Some(ty);
    }
    if key.has_param() {
      let elem = self
        .expr(&args[0], locals)
        .and_then(Self::row_type)
        .or_else(|| self.unknown_part())?;
      if !infer(key, &elem, &mut bound) {
        return None;
      }
    }
    if substitute(item, &bound, span).ok()?.is_none() {
      // An overloaded initializer can return a method owner. Preserve
      // that uncertainty through indexing and dictionary projections.
      let initial = match args.get(1) {
        None => Ty::NoneType,
        Some(value) => self.expr(value, locals).or_else(|| self.unknown_part())?,
      };
      if !infer(item, &initial, &mut bound) {
        return None;
      }
    }
    substitute(template, &bound, span).ok()?
  }
}
