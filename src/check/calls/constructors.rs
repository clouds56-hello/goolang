//! Explicit collection arguments can describe just one dictionary
//! column. Keep holes in the preview. Lower only concrete types.

use super::*;

impl Builder<'_, '_> {
  pub(in crate::check) fn collection_type(
    &self,
    name: &Ident,
    types: &[Type],
    count: usize,
    span: Span,
  ) -> Result<Ty> {
    if !matches!(name.value.as_str(), "list" | "dict" | "set" | "frozenset") {
      return Err(
        name
          .span
          .error(format!("`{}` does not take type arguments", name.value)),
      );
    }
    if count > 1 {
      return Err(span.error(format!("{} takes zero or one argument", name.value)));
    }
    let slots = self.env.type_arity[&name.value];
    let mut bound = self.type_arguments(name, types, slots)?;
    for index in 0..slots {
      bound.entry(index).or_insert(Ty::Never);
    }
    let ty = substitute(&self.env.types[&name.value], &bound, span)?
      .expect("every collection parameter has a position");
    if !related::incomplete(&ty) {
      ty.validate(false, span)?;
    } else if let Some(key) = ty.key_hint()
      && *key != Ty::Never
    {
      key.collection_key(span)?;
    }
    Ok(ty)
  }

  pub(super) fn typed_collection(
    &mut self,
    call: &Call<'_>,
    evaluated: Option<Value>,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let Call {
      name,
      types,
      args,
      prefix,
      span,
      ..
    } = *call;
    let count = args.len() + usize::from(prefix.is_some());
    let ty = self.collection_type(name, types, count, span)?;
    let input = prefix.or_else(|| args.first());
    if !related::incomplete(&ty) {
      let value = self.construct_collection(&name.value, input, evaluated, Some(&ty), span)?;
      return self.coerce(value, Some(&ty), span);
    }
    if input.is_none()
      && expected.is_none()
      && let Some(arg) = types.iter().find(|ty| placeholder(ty))
    {
      return Err(missing_type(arg.span));
    }
    // If every position is open, the ordinary constructor supplies
    // context from the rows or from the expected result.
    let column = match &ty {
      Ty::Dict(key, _) if **key != Ty::Never => Hint::Column(Column::Key, key),
      Ty::Dict(_, value) if **value != Ty::Never => Hint::Column(Column::Value, value),
      _ => return self.construct_collection(&name.value, input, evaluated, expected, span),
    };
    self.partial_dictionary(call, column, evaluated, expected)
  }

  fn partial_dictionary(
    &mut self,
    call: &Call<'_>,
    column: Hint<'_>,
    evaluated: Option<Value>,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let span = call.span;
    let input = call.split().map(|(first, _)| first);
    let (key, item) = column.dictionary();
    if let Some(ty) = context::unique(expected, |ty| {
      let Ty::Dict(k, v) = ty else { return None };
      (key.is_none_or(|t| t == k.as_ref()) && item.is_none_or(|t| t == v.as_ref())).then_some(ty)
    }) {
      let value = self.construct_collection("dict", input, evaluated, Some(ty), span)?;
      return self.coerce(value, Some(ty), span);
    }
    // Branches and computed pair sequences accept a whole input type.
    if evaluated.is_none()
      && let Some(expr) = input
      && let Some(target) = related::Preview::new(self).dictionary_target(call.name, expr, column)
    {
      TypeSize::default().include(&target, span)?;
      let value = self.construct_collection("dict", input, None, Some(&target), span)?;
      return self.coerce(value, Some(&target), span);
    }
    let value = if evaluated.is_none()
      && let Some(expr) = input
      && let Some(rows) = projections::DictInput::selected(self, expr, column)
    {
      let rows = self.selected_dict(expr, rows, column, span)?;
      self.materialize(rows)
    } else {
      self.construct_collection("dict", input, evaluated, None, span)?
    };
    let Ty::Dict(k, v) = &value.ty else {
      return Ok(value);
    };
    let ty = Ty::dict(key.unwrap_or(k).clone(), item.unwrap_or(v).clone());
    TypeSize::default().include(&ty, span)?;
    self.coerce(value, Some(&ty), span)
  }
}
