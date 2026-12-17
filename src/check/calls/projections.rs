//! Dictionary projections share lexical and receiver resolution with
//! other built-ins. Keep direct key and value reads in entry order.
use super::*;

impl Builder<'_, '_> {
  pub(super) fn dictionary_projection(
    &mut self,
    call: &Call<'_>,
    expected: Option<&Ty>,
  ) -> Result<Input> {
    let Call {
      name,
      prefix,
      args,
      span,
      ..
    } = *call;
    let Some((source, rest)) = call.split() else {
      return Err(span.error("expected 1 argument, found 0"));
    };
    let hint = if rest.is_empty()
      && let Some(target) = expected
      && !self.may_have_member(source, name, Lookup::Prelude, prefix.is_some())
    {
      related::Preview::new(self).projection_hint(source, &name.value, target)?
    } else {
      None
    };
    let expected_source = hint.as_ref().map_or(Hint::Value(None), |h| h.as_hint());
    let input = self.expr_at(source, expected_source, false)?;
    if let Some(result) = self.member_call(&input, prefix, name, args, expected, span)? {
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
