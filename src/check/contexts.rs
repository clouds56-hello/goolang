//! A Goo manager supplies two checked calls. Only PyObject needs the
//! host context protocol and can suppress an exception from the body.

use super::*;

impl Builder<'_, '_> {
  pub(super) fn with_block(
    &mut self,
    manager: &Expr,
    name: Option<&Ident>,
    body: &Block,
    header: Span,
  ) -> Result<bool> {
    // Python contexts used to supply a result hint unconditionally. Keep
    // it for an unconstrained result such as first([]), never for an
    // unknown overload or a manager with an independent receiver type.
    let needs_hint = self.env.scopes.python_imports.is_some()
      && related::Preview::for_call(self).receiver(manager) == Some(Ty::Never);
    let value = self.expr(manager, needs_hint.then_some(&Ty::PyObject))?;
    if value.ty == Ty::Never {
      return Ok(true);
    }
    let name = name.filter(|id| id.value != "_");
    if value.ty.is_python() {
      let (code, binding) = self.region(|b| {
        let binding = name.map(|id| {
          let reg = b.new_reg();
          b.bind(
            id,
            Value {
              reg,
              ty: Ty::PyObject,
            },
            false,
          );
          reg
        });
        b.block(body, Hint::Value(Some(&Ty::NoneType)), false)?;
        Ok(binding)
      })?;
      self.emit(Inst::With(value.reg, binding, code));
      return Ok(false);
    }

    let span = manager.protocol_span(header);
    let entered = self.context_call(manager, &value, span, "enter", None)?;
    // Resolve exit here, before the binding and any body-local imports.
    // Its arguments and defaults execute only when the scope is left.
    let (cleanup, exit) =
      self.region(|b| b.context_call(manager, &value, span, "exit", Some(&Ty::NoneType)))?;
    if exit.ty != Ty::NoneType {
      return Err(
        manager
          .span
          .error(format!(
            "context manager `exit` must return None, found {}",
            exit.ty
          ))
          .help("A Goo context manager always lets the pending transfer continue."),
      );
    }
    let (body, result) = self.region(|b| {
      if let Some(name) = name {
        b.bind(name, entered, false);
      }
      b.block(body, Hint::Value(Some(&Ty::NoneType)), false)
    })?;
    self.emit(Inst::Finally(body, cleanup));
    Ok(result.ty == Ty::Never)
  }

  fn context_call(
    &mut self,
    expr: &Expr,
    value: &Value,
    span: Span,
    method: &str,
    expected: Option<&Ty>,
  ) -> Result<Value> {
    let name = span.at(method.to_owned());
    let call = self
      .protocol_call(expr, value, &name, expected)
      .map_err(|mut error| {
        error.message = format!("context manager `{method}`: {}", error.message);
        error
      })?;
    call.ok_or_else(|| {
      let error = span
        .error(format!(
          "no `{method}` for context manager of type {}",
          value.ty
        ))
        .help(format!(
          "Define `{method}(self)` or bring a matching `{method}` function into scope."
        ));
      self.suggest_protocol_import(error, &name, &value.ty, |ty| {
        expected.is_none_or(|t| t == ty)
      })
    })
  }
}
