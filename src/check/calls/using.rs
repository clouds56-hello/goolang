//! Supply an omitted callback only after selecting the enclosing call.
//! Use the caller's span so that imports, visibility and local bindings
//! agree with a reference written at this call site.

use super::*;

impl Builder<'_, '_> {
  pub(super) fn using_argument(&mut self, param: &Ident, ty: &Ty, span: Span) -> Result<Reg> {
    let name = span.at(param.value.clone());
    let Ty::Function(inputs, _) = ty else {
      unreachable!("a contextual callback has a function type")
    };
    let value = self.callback_value(&name, inputs.first(), Hint::Value(Some(ty)))?;
    if value.ty != *ty && !value.ty.widens_python_to(ty) {
      return Err(
        span
          .error(format!(
            "expected {ty} for `using {}`, found {}",
            name.value, value.ty
          ))
          .help(format!(
            "Pass a matching callback with `{}: ...`.",
            name.value
          )),
      );
    }
    Ok(value.reg)
  }

  fn callback_value(
    &mut self,
    name: &Ident,
    receiver: Option<&Ty>,
    hint: Hint<'_>,
  ) -> Result<Value> {
    if let Some(receiver) = receiver
      && let Some((slot, ty)) = self.required_method(receiver, name)?
    {
      Ok(self.unbound_requirement(receiver, slot, ty, name.span))
    } else if let Some(receiver) = receiver
      && let Some(method) = self.method_targets(receiver, name, &[])?
    {
      // This is an unbound method. The generic body supplies its receiver.
      let (id, actual) = method.reference(name, Reference::Function, hint)?;
      Ok(self.value(actual, Op::Closure(id, vec![])))
    } else if self.lookup_call(name) == Lookup::Missing {
      Err(self.missing_callback(name, hint))
    } else {
      self.read_with_hint(name, hint)
    }
  }

  // Only on a failing call. The read-only preview cannot report a hidden
  // method, a shadowing local or an import suggestion. Once the inputs are
  // fixed, look up that name with an open result for the real diagnostic.
  pub(super) fn check_callback_inputs(
    &mut self,
    param: &Ident,
    ty: &Ty,
    bound: &Substitution,
    span: Span,
  ) -> Result<()> {
    let Ty::Function(formals, output) = ty else {
      return Ok(());
    };
    let mut inputs = Vec::with_capacity(formals.len());
    for formal in formals {
      let Some(input) = substitute(formal, bound, span)? else {
        return Ok(());
      };
      inputs.push(Some(input));
    }
    let name = span.at(param.value.clone());
    let receiver = inputs.first().and_then(Option::as_ref);
    let value = self.callback_value(&name, receiver, Hint::Callback(&inputs, None))?;
    let expected = inputs.into_iter().flatten().collect::<Vec<_>>();
    let label = &name.value;
    if let Ty::Function(actual, result) = &value.ty
      && Ty::callback_inputs(actual, &expected)
    {
      let mut probe = bound.clone();
      if !crate::types::infer(output, result, &mut probe) {
        return Err(span.error(format!(
          "result {result} does not match the callback type for `using {label}`"
        )));
      }
      return Ok(());
    }
    Err(
      span
        .error(format!(
          "expected ({}) => _ for `using {label}`, found {}",
          format_types(&expected, ", "),
          value.ty
        ))
        .help(format!("Pass a matching callback with `{label}: ...`.")),
    )
  }

  fn missing_callback(&self, name: &Ident, hint: Hint<'_>) -> Diagnostic {
    let error = name
      .span
      .error(format!("no callback `{}` in scope for `using`", name.value))
      .help(format!(
        "Define or import `{0}`, or pass `{0}: ...` explicitly.",
        name.value
      ));
    // An import hint must produce an actual, unambiguous reference.
    // Probe the signature without generating a closure or calling it.
    self.env.scopes.suggest_import(error, &name.value, |key| {
      self.env.by_name.get(key).is_some_and(|ids| {
        self
          .targets(name, &[], ids, None, Substitution::new())
          .is_ok_and(|targets| targets.matches_reference(name, hint))
      })
    })
  }
}
