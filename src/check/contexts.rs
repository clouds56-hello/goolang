//! Check both Goo hooks in the header's lexical scope. A status hook
//! introduces a local failure destination, but no new success type.

use super::*;

mod transfers;
pub(super) use transfers::{Handler, Transfer};

// A status hook is a handler for exactly the outcomes it can represent.
// A generic E by itself makes no promise to accept a runtime exception.
fn exception_filter(status: &Ty) -> Option<Ty> {
  match status.status_error() {
    None => Some(Ty::Exception(goo_runtime::ExceptionKind::Exception)),
    Some(ty @ (Ty::PyObject | Ty::Exception(_))) => Some(ty.clone()),
    Some(Ty::Union(items)) if items.contains(&Ty::PyObject) => Some(Ty::PyObject),
    Some(Ty::Union(items)) => {
      let classes: Vec<_> = items
        .iter()
        .filter(|ty| matches!(ty, Ty::Exception(_)))
        .cloned()
        .collect();
      (!classes.is_empty()).then(|| Ty::union(classes))
    }
    _ => None,
  }
}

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
      self.resume_after_exception();
      return Ok(false);
    }

    let span = manager.protocol_span(header);
    let entered = self.context_call(manager, &value, span, "enter", None)?;
    let hook = span.at("exit".to_owned());
    let local = self
      .vars
      .get(hook.local_key().as_ref())
      .map(|v| &v.value.ty);
    let status = self
      .exit_status(&value.ty, &hook, local)?
      .map(|ty| transfers::Status::initial(self, ty));
    // Resolve exit here, before the binding and any body-local imports.
    // Its arguments and defaults execute only when the scope is left.
    let (cleanup, exit) =
      self.region(|b| b.context_call(manager, &value, span, "exit", status.as_ref()))?;
    if status.is_some() && exit.ty.status_error().is_none() {
      return Err(span.error(format!(
        "context manager `exit` with a status must return Result<(), F>, found {}",
        exit.ty
      )));
    }
    if status.is_none() && exit.ty != Ty::NoneType {
      return Err(
        manager
          .span
          .error(format!(
            "context manager `exit` must return None, found {}",
            exit.ty
          ))
          .help(
            "To handle a failure, accept Result<(), E> or Outcome<E> and return Result<(), F>.",
          ),
      );
    }
    let lower = |b: &mut Self| {
      if let Some(name) = name {
        b.bind(name, entered, false);
      }
      b.block(body, Hint::With, false)
    };
    let Some(status) = status else {
      let (body, result) = self.region(lower)?;
      self.emit(Inst::Finally(body, cleanup));
      return Ok(result.ty == Ty::Never);
    };

    let error = status.ty.exit_input_error().unwrap();
    let success = self
      .ret
      .as_ref()
      .and_then(Ty::result_parts)
      .map_or(Ty::NoneType, |(ok, _)| ok.clone());
    let outer = self.ret.replace(Ty::result(success, error.clone()));
    let inference = self.inferred.as_mut().map(std::mem::take);
    let filter = exception_filter(&status.ty);
    let handler = Handler::new(self, &status);
    let parent = self.handler.replace(handler);
    let block = self.region(lower);
    let handler = std::mem::replace(&mut self.handler, parent).unwrap();
    let can_suppress = filter.is_some() || handler.propagates || handler.returns_result;
    self.ret = outer;
    let nested = std::mem::replace(&mut self.inferred, inference);
    let (body, result) = block?;
    if let (Some(outer), Some(nested)) = (&mut self.inferred, nested) {
      outer.merge_returns(*nested, span)?;
    }
    let body = handler.protect(self, body);
    if let Some(filter) = filter {
      handler.catch_exceptions(self, body, filter, error, span)?;
    } else {
      self.code.extend(body);
    }
    // protect() redirected checked failures and outward transfers here.
    // Unmatched exceptions unwind past this code. Calling exit from a
    // finally would incorrectly report a successful transaction.
    self.code.extend(cleanup);
    self.forward_result(&exit, span).map_err(|mut error| {
      error.message = format!("context manager `exit`: {}", error.message);
      error
    })?;
    handler.resume(self);
    Ok(result.ty == Ty::Never && !can_suppress)
  }

  pub(super) fn context_tail(&mut self, expr: &Expr) -> Result<Value> {
    let hint = self.context_hint(expr);
    let value = self.expr(expr, hint.as_ref())?;
    self.finish_value(value, Hint::With, expr.span)
  }

  // A bare Result constructor may leave one type parameter open.
  // Complete only the missing positions. A break carries its value
  // across any inner managers before the enclosing loop reports it.
  fn context_hint(&self, expr: &Expr) -> Option<Ty> {
    let expected = self
      .ret
      .as_ref()
      .and_then(Ty::result_parts)
      .map(|(_, err)| err);
    if !matches!(expr.value, ExprKind::Loop(..)) {
      let call = expr.value.call_site()?;
      let ExprKind::Variant(path, variant) = &call.callee.value else {
        return None;
      };
      if !path.args.is_empty() || !call.types.is_empty() {
        return None;
      }
      let (ok, err) = self.env.lookup_type(&path.name)?.result_parts()?;
      // The error parameter can guide literals such as Err([]) even
      // when the payload by itself gives no element type.
      if variant.value == "Err"
        && err.has_param()
        && let Some(error) = expected
      {
        let ok = if ok.has_param() {
          Ty::NoneType
        } else {
          ok.clone()
        };
        return Some(Ty::result(ok, error.clone()));
      }
    }
    let preview = related::Preview::new(self).receiver(expr)?;
    let (ok, err) = preview.result_parts()?;
    let hint = match (ok, err) {
      (Ty::Never, err) => Ty::result(Ty::NoneType, expected.unwrap_or(err).clone()),
      (ok, Ty::Never) => Ty::result(ok.clone(), expected.cloned().unwrap_or(Ty::NoneType)),
      _ => return None,
    };
    related::usable_hint(&hint).then_some(hint)
  }

  fn context_call(
    &mut self,
    expr: &Expr,
    value: &Value,
    span: Span,
    method: &'static str,
    status: Option<&Value>,
  ) -> Result<Value> {
    let name = span.at(method.to_owned());
    // This private binding belongs only to the cleanup region. Pass it
    // through normal argument checking, including generic substitution.
    let input = status.map(|status| {
      let id = span.at("$context_status".to_owned());
      self.bind(&id, status.clone(), false);
      span.at(ExprKind::Var(id))
    });
    let simple = method == "exit" && input.is_none();
    let call = self
      .protocol_call(
        expr,
        value,
        &name,
        input.as_slice(),
        simple.then_some(&Ty::NoneType),
      )
      .map_err(|mut error| {
        error.message = format!("context manager `{method}`: {}", error.message);
        error
      })?;
    let call = call.ok_or_else(|| {
      let error = span
        .error(format!(
          "no `{method}` for context manager of type {}",
          value.ty
        ))
        .help(format!(
          "Define `{method}(self)` or bring a matching `{method}` function into scope."
        ));
      self.suggest_protocol_import(error, &name, &value.ty, |ty| {
        method == "enter" || ty == &Ty::NoneType
      })
    })?;
    if let Some(facts) = &mut self.generated.inspection {
      facts.context_hook(
        expr,
        method,
        status,
        &call.ty,
        self.generics,
        self.code.last(),
      );
    }
    Ok(call)
  }
}
