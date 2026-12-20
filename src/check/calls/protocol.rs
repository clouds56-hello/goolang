//! Implicit zero-argument dot calls on an already evaluated receiver.
//! A loop asks for `iter`. A context asks for `enter` and `exit`.

use super::*;

pub(in crate::check) enum ProtocolTarget<'p> {
  Function(Targets<'p>),
  Local,
  Field(usize, Ty),
}

impl<'p> Builder<'p, '_> {
  // Discovering a compatible free function can suggest an import, but
  // can never make that function visible at the call site.
  pub(in crate::check) fn suggest_protocol_import(
    &self,
    error: Diagnostic,
    name: &Ident,
    source: &Ty,
    valid: impl Fn(&Ty) -> bool,
  ) -> Diagnostic {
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
          valid(&ty)
        })
      })
    })
  }

  // Share the same lookup between type preview and actual lowering.
  // A method with a bad signature must not fall back to a free function.
  pub(in crate::check) fn protocol_target(
    &self,
    ty: &Ty,
    name: &Ident,
    local: bool,
  ) -> Result<Option<ProtocolTarget<'p>>> {
    if let Some(targets) = self.method_targets(ty, name, &[])? {
      return Ok(Some(ProtocolTarget::Function(targets)));
    }
    if local {
      return Ok(Some(ProtocolTarget::Local));
    }
    if self.env.overloads(name).is_some() {
      return Ok(Some(ProtocolTarget::Function(
        self.function_targets(name, &[])?,
      )));
    }
    Ok(match self.lookup_field(ty, name)? {
      Some((index, f @ (Ty::Function(..) | Ty::PyObject | Ty::PythonClass(_)))) => {
        Some(ProtocolTarget::Field(index, f))
      }
      _ => None,
    })
  }

  pub(in crate::check) fn protocol_call(
    &mut self,
    expr: &Expr,
    value: &Value,
    name: &Ident,
    expected: Option<&Ty>,
  ) -> Result<Option<Value>> {
    let local = self.lookup_call(name) == Lookup::Local;
    let Some(target) = self.protocol_target(&value.ty, name, local)? else {
      return Ok(None);
    };
    let span = name.span;
    let (function, receiver) = match target {
      ProtocolTarget::Function(targets) => {
        let args = Arguments::new(Some(expr), &[], &[], Some(value.clone()));
        return self.direct(name, targets, args, expected, span).map(Some);
      }
      ProtocolTarget::Local => (self.read(name)?, Some(value.clone())),
      ProtocolTarget::Field(index, ty) => {
        (self.value(ty, Op::Field(value.reg, index as u32)), None)
      }
    };
    if function.ty.is_python() {
      self
        .python_call(function, receiver, &[], &[], &[], python::Site::Value(span))
        .map(Some)
    } else {
      self.invoke(function, span, receiver, &[], span).map(Some)
    }
  }
}
