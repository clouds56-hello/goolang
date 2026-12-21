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
  pub(super) fn is_dictionary_local(name: &Ident, base: &Expr, scope: Option<&Scope<'_>>) -> bool {
    matches!(&base.value, ExprKind::Var(local)
      if name.local_key() == local.local_key()
        && scope.and_then(|s| s.get(local.local_key().as_ref()))
          .is_some_and(|binding| *binding.ty == Ty::Never))
  }

  // Only direct uses of this dictionary identify a column. A lexical
  // function called `get`, for instance, can have unrelated arguments.
  pub(super) fn dictionary_operand<'e>(
    &self,
    expr: &'e Expr,
    scope: Option<&Scope<'_>>,
    name: &Ident,
    column: Column,
  ) -> Option<&'e Expr> {
    use ExprKind as E;
    match &expr.value {
      E::Index(base, key) | E::Binary(Binary::In, key, base)
        if matches!(column, Column::Key) && Self::is_dictionary_local(name, base, scope) =>
      {
        Some(key)
      }
      E::Call(callee, args) => {
        let (op, base, args) = match &callee.value {
          E::Var(op) => {
            let (base, args) = args.split_first()?;
            (op, base, args)
          }
          E::Field(base, op) => (op, base.as_ref(), args.as_slice()),
          _ => return None,
        };
        if !Self::is_dictionary_local(name, base, scope)
          || self.variable(op, scope?).is_some()
          || self.builder.env.overloads(op).is_some()
        {
          return None;
        }
        match (op.value.as_str(), column) {
          ("contains" | "get" | "insert" | "remove", Column::Key) => args.first(),
          ("get" | "insert", Column::Value) => args.get(1),
          _ => None,
        }
      }
      _ => None,
    }
  }

  // Prefer evidence from known peers, including an early empty literal.
  // If an overloaded expression prevents that, keep its surrounding shape
  // without trying to predict the overloaded result.
  pub(in crate::check) fn collection_shape(&mut self, source: &Expr) -> Option<Ty> {
    let scope = Some(&Scope::new());
    self
      .expr(source, scope)
      .or_else(|| self.receiver_in(source, scope))
  }

  // Keep completed results intact. Only the direct constructors can
  // select a literal representation from the expected value type.
  fn dictionary_context(&mut self, source: &Expr, shape: &mut Ty, expected: Option<&Ty>) -> bool {
    let Ty::Dict(key, value) = shape else {
      return false;
    };
    let partial = incomplete(key) || incomplete(value);
    if let Some(ty) = expected
      && **value != *ty
      && !matches!(ty, Ty::Union(ts) if crate::types::fits_union(value, ts))
    {
      if !usable_hint(key)
        || matches!(
          source.value,
          ExprKind::Block(_) | ExprKind::If(..) | ExprKind::Match(..) | ExprKind::Loop(..)
        )
      {
        let target = Ty::dict((**key).clone(), ty.clone());
        if self.shared_input(source, &target) == Some(true) {
          **value = ty.clone();
          return true;
        }
      }
      if incomplete(value) {
        let _ = fill(value, ty.clone(), Evidence::PreferLeft);
      }
    }
    partial
  }

  // Resolve required indexes without consulting the key unless the
  // source is already known to be a dictionary with a missing key.
  pub(in crate::check) fn indexed_source(
    &mut self,
    source: &Expr,
    context: Hint<'_>,
  ) -> Option<Ty> {
    use ExprKind as E;
    let expected = context.known();
    let sequence = traversal::can_yield_rows(source);
    let projection = matches!(source.value, E::Index(..))
      || matches!(&source.value, E::Field(_, name) if name.value.parse::<usize>().is_ok());
    if !sequence
      && !projection
      && !matches!(
        source.value,
        E::Block(_) | E::If(..) | E::Match(..) | E::Loop(..)
      )
    {
      return None;
    }
    let mut ty = self.collection_shape(source)?;
    if let Ty::List(elem) = &mut ty {
      if !sequence || !incomplete(elem) {
        return None;
      }
      merge(elem, expected?.clone())?;
      return self.valid(ty);
    }
    // A callback may already have an annotated input and a complete
    // result. Preserve that independent result before filling any holes.
    if matches!(ty, Ty::Dict(..))
      && incomplete(&ty)
      && let Some(actual @ Ty::Dict(..)) = self.receiver_in(source, Some(&Scope::new()))
    {
      ty = actual;
    }
    if matches!(&ty, Ty::Dict(key, _) if usable_hint(key))
      && (projection || self.builder.projects_dictionary(source))
    {
      return None;
    }
    // A callback consumer such as map may supply just the parameters.
    // Its return type can come from the initializer even with no keys.
    if let Ty::Dict(key, item) = &mut ty
      && **key == Ty::Never
      && incomplete(item)
      && let Hint::Callback(params, output) = context
      && let Some([_, init]) = self.builder.dict_from_keys_args(source)
    {
      let inputs = params
        .iter()
        .map(Option::as_ref)
        .collect::<Option<Vec<_>>>()?;
      if let Some(result) = output
        .cloned()
        .or_else(|| self.callback_with_inputs(init, &inputs, &Scope::new()))
      {
        **item = Ty::function(inputs.into_iter().cloned().collect(), result);
      }
    }
    if self.dictionary_context(source, &mut ty, expected)
      && let Ty::Dict(key, value) = &ty
      && (**key == Ty::Never || usable_hint(key))
      && (usable_hint(value) || (**key == Ty::Never && obscured(value)))
    {
      Some(ty)
    } else {
      None
    }
  }

  // An empty dictionary can take its key from the lookup. Context
  // and a fallback can fill holes without changing known row fields.
  pub(in crate::check) fn lookup_context(
    &mut self,
    source: &Expr,
    expected: Option<&Ty>,
    fallback: Option<&Expr>,
  ) -> LookupContext {
    use LookupContext::*;
    let scope = Some(&Scope::new());
    let mut ty = match self.expr(source, scope) {
      Some(ty) => ty,
      // A pending reference can take a callback type. A call with an
      // unknown result still owns its type, including its integer width.
      None => match self.receiver_in(source, scope) {
        Some(ty @ (Ty::Dict(..) | Ty::List(_)))
          if ty.key_hint() == Some(&Ty::Never) || (missing(&ty) && !obscured(&ty)) =>
        {
          ty
        }
        Some(Ty::List(_)) => return Sequence,
        // An unexamined input can still be a dictionary. A list hint
        // could force a generic wrapper to return the wrong collection.
        _ => return Independent,
      },
    };
    if self.builder.tuple_literal_width(source).is_some() {
      let Some(item) = ty.sequence_element() else {
        return Sequence;
      };
      // Only the element participates in lookup inference. The literal
      // keeps its arity and representation when it receives this hint.
      ty = Ty::list(item.clone());
    } else if matches!(ty, Ty::Tuple(_)) && text::part_shape(source, expected).is_some() {
      return Sequence;
    }
    // A list of annotated callbacks can supply the fallback's missing
    // parameters. A fallback with its own compatible type stays independent.
    if expected.is_none()
      && let Ty::List(item) = &ty
      && matches!(**item, Ty::Function(..))
      && incomplete(item)
      && let Some(other) = fallback
      && let Some(Ty::List(actual)) = self.receiver_in(source, scope)
      && usable_hint(&actual)
      && self.shared_input(other, &actual) == Some(true)
    {
      return Independent;
    }
    // An independently typed fallback has priority over a sketch.
    // Inspect a lambda's annotations only if the fallback itself needs
    // a parameter type, or there is no fallback to complete the value.
    if expected.is_none()
      && let Ty::Dict(key, value) = &ty
      && incomplete(value)
      && match fallback {
        None => **key == Ty::Never,
        Some(expr) => match &expr.value {
          ExprKind::Lambda(params, _) => params.iter().any(|(_, ty)| ty.is_none()),
          _ if peers::reference(expr) => self.receiver_in(expr, scope) == Some(Ty::Never),
          _ => false,
        },
      }
      && let Some(actual @ Ty::Dict(..)) = self.receiver_in(source, scope)
    {
      ty = actual;
    }
    let partial = incomplete(&ty);
    // Option<V> fixes the entire payload. Inject a union member before
    // building the option, including when a literal still has holes.
    if fallback.is_none()
      && partial
      && let Some(payload @ Ty::Union(_)) = expected
      && let Ty::Dict(key, value) = &mut ty
      && (self.builder.dictionary_literal(source) || **value == Ty::Never)
    {
      **value = payload.clone();
      return if usable_hint(key) {
        Values(ty)
      } else {
        Incomplete(ty)
      };
    }
    if matches!(&ty, Ty::Dict(k, v) if **k == Ty::Never && obscured(v)) {
      return Key;
    }
    if self.dictionary_context(source, &mut ty, expected) {
      return if partial { Incomplete(ty) } else { Values(ty) };
    }
    let item = match &mut ty {
      Ty::List(item) if !incomplete(item) => return Sequence,
      Ty::List(item) => item,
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
      if known_key && let Err(error) = key.collection_key(source.span, self.builder.generics) {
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

  // Combine the chosen column with the other column from the source.
  // The source may be a computed mapping or an iterable of pairs.
  pub(in crate::check) fn dictionary_target(
    &mut self,
    name: &Ident,
    expr: &Expr,
    column: Hint<'_>,
  ) -> Option<Ty> {
    let Ty::Dict(key, item) =
      self.prelude_result(name, Some((expr, &[])), None, Some(&Scope::new()))?
    else {
      return None;
    };
    match column {
      Hint::Column(Column::Key, k) => Some(Ty::dict(k.clone(), self.valid(*item)?)),
      Hint::Column(Column::Value, v) => Some(Ty::dict(self.valid(*key)?, v.clone())),
      _ => None,
    }
  }

  pub(super) fn key_dictionary(
    &mut self,
    path: &TypePath,
    template: &Ty,
    args: &[Expr],
    locals: Option<&Scope<'_>>,
  ) -> Option<Ty> {
    let (template, slots) = self.builder.env.expression_template(path, template).ok()?;
    let template = template.as_ref();
    let Ty::Dict(key, item) = template else {
      return None;
    };
    let mut bound = self
      .builder
      .owner_bindings(path, template, slots, None)
      .ok()?;
    let span = path.name.span;
    if let Some(ty) = substitute(template, &bound, span).ok()? {
      return Some(ty);
    }
    if substitute(key, &bound, span).ok()?.is_none() {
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
