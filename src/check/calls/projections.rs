//! Dictionary projections share lexical and receiver resolution with
//! other built-ins. Keep direct key and value reads in entry order.
use super::*;

// Only literal rows allow a value hint to bypass the type of the key.
pub(super) enum DictInput {
  Pairs,
  Mapping,
}

impl DictInput {
  pub(super) fn selected(builder: &Builder<'_, '_>, source: &Expr, hint: Hint<'_>) -> Option<Self> {
    match hint {
      Hint::Select(Selector::Index, _) | Hint::Column(Column::Value, _) => {
        Self::literal(builder, source)
      }
      Hint::Column(Column::Key, _) => {
        match related::Preview::new(builder).collection_shape(source)? {
          Ty::Dict(..) => Some(Self::Mapping),
          Ty::List(_) | Ty::Tuple(_) => Some(Self::Pairs),
          _ => None,
        }
      }
      _ => None,
    }
  }

  fn literal(builder: &Builder<'_, '_>, expr: &Expr) -> Option<Self> {
    use ExprKind as E;
    match &expr.value {
      E::Dict(_) => Some(Self::Mapping),
      E::Call(..) if builder.projects_dictionary(expr) => Some(Self::Mapping),
      E::List(_) => Some(Self::Pairs),
      _ if builder.tuple_literal_width(expr).is_some() => Some(Self::Pairs),
      E::Comprehension(out, _) => match **out {
        Projection::List(_) => Some(Self::Pairs),
        Projection::Dict(..) => Some(Self::Mapping),
        Projection::Set(_) => None,
      },
      _ => None,
    }
  }
}

impl Builder<'_, '_> {
  pub(in crate::check) fn dictionary_literal(&self, expr: &Expr) -> bool {
    matches!(DictInput::literal(self, expr), Some(DictInput::Mapping))
  }

  // Only a built-in constructor on literal rows or another such
  // constructor can pass a hint through the value column of a copy.
  pub(in crate::check) fn projects_dictionary(&self, expr: &Expr) -> bool {
    use ExprKind as E;
    let E::Call(callee, args) = &expr.value else {
      return false;
    };
    if matches!(callee.value, E::Variant(..)) {
      return self.dict_from_keys_args(expr).is_some();
    }
    let Some(call) = callee.value.call_name() else {
      return false;
    };
    let Some((input, [])) = call.split(args) else {
      return false;
    };
    self.env.scopes.operation(&call.name.value, call.name.span) == "dict"
      && self.lookup_call(call.name) == Lookup::Prelude
      && DictInput::literal(self, input).is_some()
  }

  pub(in crate::check) fn dict_from_keys_args<'e>(&self, expr: &'e Expr) -> Option<&'e [Expr]> {
    let ExprKind::Call(callee, args) = &expr.value else {
      return None;
    };
    let ExprKind::Variant(path, name) = &callee.value else {
      return None;
    };
    (self.open_types(&path.args)
      && (1..=2).contains(&args.len())
      && matches!(
        self.env.builtin_member(path, name),
        Some(crate::resolve::BuiltinMember::DictFromKeys(_))
      ))
    .then_some(args)
  }

  // A selected literal row can infer just the second field. For an
  // option whose payload is a union the field itself needs the full type.
  pub(super) fn selected_dict(
    &mut self,
    source: &Expr,
    rows: DictInput,
    hint: Hint<'_>,
    span: Span,
  ) -> Result<Input> {
    let (pair, field);
    let input = match (rows, hint) {
      (DictInput::Mapping, _) => hint,
      (DictInput::Pairs, Hint::Select(Selector::Index, next)) => {
        field = Hint::Select(Selector::Field(1), next);
        Hint::Select(Selector::Index, &field)
      }
      (DictInput::Pairs, Hint::Column(Column::Key, key))
        if self.tuple_literal_width(source).is_some() =>
      {
        pair = Ty::Tuple(vec![key.clone(), Ty::Never]);
        Hint::TupleItems(&pair)
      }
      (DictInput::Pairs, Hint::Column(Column::Key, key)) => {
        // A zip may have an untyped first column and a computed second one.
        pair = Ty::list(Ty::Tuple(vec![key.clone(), Ty::Never]));
        Hint::Shape(&pair)
      }
      (DictInput::Pairs, Hint::Column(Column::Value, ty)) => {
        pair = Ty::Tuple(vec![Ty::Never, ty.clone()]);
        field = Hint::Shape(&pair);
        Hint::Select(Selector::Index, &field)
      }
      _ => unreachable!(),
    };
    let value = self.expr_at(source, input, false)?;
    self
      .construct_collection("dict", None, Some(value), None, span)
      .map(Input::Value)
  }

  pub(super) fn dictionary_projection(
    &mut self,
    call: &Call<'_>,
    expected: Option<&Ty>,
  ) -> Result<Input> {
    let Call { name, span, .. } = *call;
    let Some((source, rest)) = call.split() else {
      return Err(span.error("expected 1 argument, found 0"));
    };
    let hint = if rest.is_empty()
      && let Some(target) = expected
      && call.member.is_none()
    {
      related::Preview::new(self).projection_hint(source, &name.value, target)?
    } else {
      None
    };
    let expected_source = hint.as_ref().map_or(Hint::Value(None), |h| h.as_hint());
    let input = self.expr_at(source, expected_source, false)?;
    if let Some(result) = self.member_call(&input, call, expected)? {
      return Ok(Input::Value(result));
    }
    arity(span, 1 + rest.len(), 1)?;
    if input.ty == Ty::Never {
      return Ok(Input::Value(input));
    }
    if !matches!(input.ty, Ty::Dict(..)) {
      return Err(span.error(format!("cannot call `{}` on {}", name.value, input.ty)));
    }
    match name.value.as_str() {
      "items" => self.entries(&input, span).map(Input::Value),
      "keys" => self
        .dictionary_column(&input, Column::Key, span)
        .map(Input::Rows),
      "values" => self
        .dictionary_column(&input, Column::Value, span)
        .map(Input::Rows),
      _ => unreachable!("expected a dictionary projection"),
    }
  }
}
