//! Evaluate a loop source once. Its iter adapter can supply a sequence,
//! a cursor with an explicit next role or a Python iterable.

use super::*;

impl Builder<'_, '_> {
  pub(in crate::check) fn for_source<T>(
    &mut self,
    iteration: &Iteration,
    body: impl FnOnce(&mut Self, traversal::Row) -> Result<T>,
  ) -> Result<T> {
    let expr = &iteration.iter;
    let input = match self.input(expr, None)? {
      Input::Value(value) if value.ty.can_supply_iteration() => {
        let source = if self.env.direct_cursor(&value.ty) {
          value
        } else {
          self.call_iter(iteration, value)?
        };
        if self.env.is_cursor(&source.ty) {
          return self.for_cursor(iteration, source, body);
        }
        Input::Value(source)
      }
      other => other,
    };
    if let Input::Value(source) = &input
      && source.ty.is_python()
    {
      let item = self
        .env
        .python
        .loop_item(self.env.scopes, &source.ty, iteration.protocol_span());
      return self.for_python(source.reg, item, body);
    }
    let rows = self.prepare_rows(input, expr.span)?;
    self.for_rows(rows, body)
  }

  fn for_python<T>(
    &mut self,
    source: Reg,
    ty: Ty,
    body: impl FnOnce(&mut Self, traversal::Row) -> Result<T>,
  ) -> Result<T> {
    let cursor = self.python_value(PythonOp::Iter(source));
    // Never compare a Python value for equality or use None as a marker.
    let end = self.op(Op::Python(Box::new(PythonOp::IterEnd)));
    self.loop_region(|b| {
      let item = b.python_value(PythonOp::Next(cursor.reg, end));
      let done = b.op(Op::Python(Box::new(PythonOp::IsEnd(item.reg, end))));
      b.emit(Inst::If(done, vec![Inst::Break], vec![]));
      let item = if ty == Ty::PyObject {
        item
      } else {
        b.check_python_result(
          item.reg,
          &ty,
          format!("expected Python iterator item of type {ty}"),
        )
      };
      body(b, traversal::Row::Item(item))
    })
  }

  fn for_cursor<T>(
    &mut self,
    iteration: &Iteration,
    source: Value,
    body: impl FnOnce(&mut Self, traversal::Row) -> Result<T>,
  ) -> Result<T> {
    let name = iteration.protocol_span().at("next".to_owned());
    let cursor = self.value(source.ty, Op::Copy(source.reg));
    self.loop_region(|b| {
      let step = b
        .protocol_call(&iteration.iter, &cursor, &name, &[], None)?
        .expect("a cursor declares its next method");
      let item = step
        .ty
        .step_item(&cursor.ty)
        .expect("validated next result");
      let done = b.op(Op::Field(step.reg, 0));
      b.emit(Inst::If(done, vec![Inst::Break], vec![]));
      let pair = b.op(Op::Field(step.reg, 1));
      // Install the successor before a guard or continue can skip the body.
      b.emit(Inst::Set(cursor.reg, Op::Field(pair, 1)));
      let value = b.value(item.clone(), Op::Field(pair, 0));
      body(b, traversal::Row::Item(value))
    })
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
      ty.is_python()
        || self.env.is_cursor(ty)
        || ty.key_hint().or_else(|| ty.sequence_element()).is_some()
    })
  }

  fn call_iter(&mut self, iteration: &Iteration, value: Value) -> Result<Value> {
    let span = iteration.protocol_span();
    let name = span.at("iter".to_owned());
    let Some(source) = self.protocol_call(&iteration.iter, &value, &name, &[], None)? else {
      return Err(self.missing_iter(&value.ty, &name));
    };
    if !source.ty.is_python()
      && !self.env.is_cursor(&source.ty)
      && source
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
            "Return a built-in iterable or a type with `#[protocol(next)]`. The loop calls `iter` only once.",
          ),
      );
    }
    Ok(source)
  }
}
