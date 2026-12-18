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
    let hint = Hint::Value(Some(ty));
    let value = if let Some(receiver) = inputs.first()
      && let Some(method) = self.method_targets(receiver, &name, &[])?
    {
      // This is an unbound method. The generic body supplies its receiver.
      let (id, actual) = method.reference(&name, Reference::Function, hint)?;
      self.value(actual, Op::Closure(id, vec![]))
    } else if self.lookup_call(&name) == Lookup::Missing {
      return Err(self.missing_callback(&name, ty));
    } else {
      self.read_with_hint(&name, hint)?
    };
    if value.ty != *ty {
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

  fn missing_callback(&self, name: &Ident, ty: &Ty) -> Diagnostic {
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
          .and_then(|targets| targets.reference(name, Reference::Function, Hint::Value(Some(ty))))
          .is_ok_and(|(_, actual)| actual == *ty)
      })
    })
  }
}
