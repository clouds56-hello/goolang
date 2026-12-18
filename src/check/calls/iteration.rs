//! A loop can ask its source for a sequence once. The receiver has
//! already run, so use its value for both lookup and the first argument.

use super::*;

pub(in crate::check) enum IterationTarget<'p> {
  Function(Targets<'p>),
  Local,
  Field(usize, Ty),
}

impl<'p> Builder<'p, '_> {
  // Both lowering and type preview use the same order as a dot call.
  // A selected method cannot fall through to a lexical function.
  pub(in crate::check) fn iteration_target(
    &self,
    ty: &Ty,
    name: &Ident,
    local: bool,
  ) -> Result<Option<IterationTarget<'p>>> {
    if let Some(targets) = self.method_targets(ty, name, &[])? {
      return Ok(Some(IterationTarget::Function(targets)));
    }
    if local {
      return Ok(Some(IterationTarget::Local));
    }
    if self.env.overloads(name).is_some() {
      return Ok(Some(IterationTarget::Function(
        self.function_targets(name, &[])?,
      )));
    }
    Ok(match self.lookup_field(ty, name)? {
      Some((index, f @ Ty::Function(..))) => Some(IterationTarget::Field(index, f)),
      _ => None,
    })
  }

  pub(in crate::check) fn loop_source(&mut self, expr: &Expr) -> Result<traversal::Rows> {
    let input = self.input(expr, None)?;
    let input = match input {
      Input::Value(value) if value.ty.can_supply_iteration() => {
        Input::Value(self.call_iter(expr, value)?)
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
    // Only suggest an import that accepts this source and produces a
    // sequence. Discovery cannot make the function available to the loop.
    self.env.scopes.suggest_import(error, &name.value, |key| {
      self.env.by_name.get(key).is_some_and(|ids| {
        ids.iter().any(|&id| {
          let sig = &self.env.functions[id];
          let mut bound = Substitution::new();
          if !sig.accepts_count(1) || !crate::types::accepts(&sig.params[0], source, &mut bound) {
            return false;
          }
          let Ok(Some(ty)) = substitute(&sig.result, &bound, name.span) else {
            return false;
          };
          ty.key_hint().or_else(|| ty.sequence_element()).is_some()
        })
      })
    })
  }

  fn call_iter(&mut self, expr: &Expr, value: Value) -> Result<Value> {
    let span = expr.span;
    let name = span.at("iter".to_owned());
    let local = self.lookup_call(&name) == Lookup::Local;
    let Some(target) = self.iteration_target(&value.ty, &name, local)? else {
      return Err(self.missing_iter(&value.ty, &name));
    };
    let source = match target {
      IterationTarget::Function(targets) => {
        let args = Arguments::new(Some(expr), &[], &[], Some(value));
        self.direct(&name, targets, args, None, span)?
      }
      IterationTarget::Local => {
        let f = self.read(&name)?;
        self.invoke(f, span, Some(value), &[], span)?
      }
      IterationTarget::Field(index, ty) => {
        let f = self.value(ty, Op::Field(value.reg, index as u32));
        self.invoke(f, span, None, &[], span)?
      }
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
