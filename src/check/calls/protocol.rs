//! Implicit dot calls on an already evaluated receiver.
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
          let status = name.value == "exit" && sig.required() == 2;
          if !(sig.accepts_count(1) || status)
            || !crate::types::accepts(&sig.params[0], source, &mut bound)
          {
            return false;
          }
          let Ok(Some(ty)) = substitute(&sig.result, &bound, name.span) else {
            return false;
          };
          if status {
            return ty.status_error().is_some()
              && matches!(substitute(&sig.params[1], &bound, name.span),
                Ok(Some(input)) if input.exit_input_error().is_some());
          }
          valid(&ty)
        })
      })
    })
  }

  /// Resolve the input of a status hook at the header, before the body
  /// can introduce its own imports or shadow a lexical callback.
  pub(in crate::check) fn exit_status(
    &self,
    receiver: &Ty,
    name: &Ident,
    local: Option<&Ty>,
  ) -> Result<Option<Ty>> {
    let status = match self.protocol_target(receiver, name, local.is_some())? {
      Some(ProtocolTarget::Function(targets)) => {
        let mut status = None;
        for target in &targets.choices {
          let sig = &self.env.functions[target.id];
          if sig.required() != 2 {
            continue;
          }
          let mut bound = targets.initial.clone();
          if !crate::types::accepts(&target.params[0], receiver, &mut bound) {
            continue;
          }
          let input = substitute(&target.params[1], &bound, name.span)?.ok_or_else(|| {
            name
              .span
              .error("cannot infer the context manager's exit status from its receiver")
          })?;
          // An unrelated two-argument overload must not hide a normal
          // cleanup hook. Prefer a status hook when both forms exist.
          if targets.choices.len() > 1 && input.exit_input_error().is_none() {
            continue;
          }
          if status.as_ref().is_some_and(|ty| *ty != input) {
            return Err(name.span.error("ambiguous context manager `exit` status"));
          }
          status = Some(input);
        }
        status
      }
      Some(ProtocolTarget::Local) => match local {
        Some(Ty::Function(params, _)) if params.len() == 2 => Some(params[1].clone()),
        _ => None,
      },
      Some(ProtocolTarget::Field(_, Ty::Function(mut params, _))) if params.len() == 1 => {
        params.pop()
      }
      _ => None,
    };
    if status
      .as_ref()
      .is_some_and(|ty| ty.exit_input_error().is_none())
    {
      return Err(
        name
          .span
          .error("context manager `exit` must accept a Result<(), E> status or Outcome<E>")
          .help("Use `exit(self) -> ()` for cleanup or return `Result<(), F>` from a status hook."),
      );
    }
    Ok(status)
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
      Some((index, f)) if f.is_python() || matches!(f, Ty::Function(..)) => {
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
    inputs: &[Expr],
    expected: Option<&Ty>,
  ) -> Result<Option<Value>> {
    let local = self.lookup_call(name) == Lookup::Local;
    let Some(target) = self.protocol_target(&value.ty, name, local)? else {
      return Ok(None);
    };
    let span = name.span;
    let (function, receiver) = match target {
      ProtocolTarget::Function(targets) => {
        let args = Arguments::new(Some(expr), inputs, &[], Some(value.clone()));
        return self.direct(name, targets, args, expected, span).map(Some);
      }
      ProtocolTarget::Local => (self.read(name)?, Some(value.clone())),
      ProtocolTarget::Field(index, ty) => {
        (self.value(ty, Op::Field(value.reg, index as u32)), None)
      }
    };
    if function.ty.is_python() {
      self
        .python_call(
          function,
          receiver,
          inputs,
          &[],
          &[],
          python::Site::Value(span),
        )
        .map(Some)
    } else {
      self
        .invoke(function, span, receiver, inputs, span)
        .map(Some)
    }
  }
}
