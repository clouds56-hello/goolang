//! A loop can ask its source for a sequence once. The receiver has
//! already run, so use its value for both lookup and the first argument.

use super::*;

impl Builder<'_, '_> {
  pub(in crate::check) fn loop_source(&mut self, iteration: &Iteration) -> Result<traversal::Rows> {
    let expr = &iteration.iter;
    let input = self.input(expr, None)?;
    let input = match input {
      Input::Value(value) if value.ty.can_supply_iteration() => {
        Input::Value(self.call_iter(iteration, value)?)
      }
      other => other,
    };
    self.prepare_rows(input, expr.span)
  }

  fn missing_iter(&self, source: &Ty, name: &Ident) -> Diagnostic {
    let error = if let Ty::Param(index) = source
      && let Some(param) = self.generics.get(*index)
    {
      name
        .span
        .error(format!(
          "cannot iterate over type parameter `{}`",
          param.value
        ))
        .help("Pass a callback named `iter` that returns a sequence, or call it explicitly.")
    } else {
      name
        .span
        .error(format!("expected a sequence, found {source}"))
        .help("Define an `iter(self)` method or bring a function named `iter` into scope.")
    };
    self.suggest_protocol_import(error, name, source, |ty| {
      ty.key_hint().or_else(|| ty.sequence_element()).is_some()
    })
  }

  fn call_iter(&mut self, iteration: &Iteration, value: Value) -> Result<Value> {
    let span = iteration.protocol_span();
    let name = span.at("iter".to_owned());
    let Some(source) = self.protocol_call(&iteration.iter, &value, &name, None)? else {
      return Err(self.missing_iter(&value.ty, &name));
    };
    if source
      .ty
      .key_hint()
      .or(source.ty.checked_element(span)?)
      .is_none()
    {
      return Err(
        span
          .error(format!(
            "`iter` must return an iterable, found {}",
            source.ty
          ))
          .help(
            "Return a list, range or another built-in iterable. The loop calls `iter` only once.",
          ),
      );
    }
    Ok(source)
  }
}
