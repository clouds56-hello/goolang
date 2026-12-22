//! Live receiver calls through a structural interface.

use super::*;

impl Builder<'_, '_> {
  fn python_requirement_signature(
    &self,
    receiver: &Ty,
    name: &Ident,
    role: Option<InterfaceRole>,
    signature: &Ty,
  ) -> Result<Option<Arc<Callable>>> {
    let env = self.env;
    let span = name.span;
    if role == Some(InterfaceRole::GetItem) {
      let Ty::Function(params, _) = signature else {
        unreachable!()
      };
      if let Some(sig) = env
        .python
        .getitem(env.scopes, receiver, None, span, || params[0].is_python())
      {
        return Ok(Some(sig));
      }
    }
    // A type source can also declare a non-callable special attribute.
    let special = role.map(|op| span.at(format!("__{}__", op.name())));
    let member = special.as_ref().unwrap_or(name);
    match env.python.attribute(env.scopes, receiver, member) {
      Some(ty) if ty.is_python() => Ok(env.python.invoke(env.scopes, &ty, span)),
      Some(ty) => Err(span.error(format!(
        "cannot call Python attribute `{}` of type `{ty}`",
        member.value
      ))),
      None if role == Some(InterfaceRole::GetItem) => Ok(None),
      None => Ok(env.python.method(env.scopes, receiver, member, || None)),
    }
  }

  // A known key can select one overload before an interface's item
  // type has been inferred. Open input types provide no such evidence.
  pub(in crate::check) fn python_requirement_result(
    &self,
    receiver: &Ty,
    name: &Ident,
    role: Option<InterfaceRole>,
    signature: &Ty,
  ) -> Result<Option<Ty>> {
    let Some(sig) = self.python_requirement_signature(receiver, name, role, signature)? else {
      return Ok(None);
    };
    let Ty::Function(params, _) = signature else {
      unreachable!()
    };
    let result = if !sig.overloaded() {
      &sig.result
    } else if params.iter().any(Ty::has_param) {
      sig.expanded().result
    } else {
      sig
        .requirement(params, name.span, |a, b| {
          self.env.python.accepts(self.env.scopes, name.span, a, b)
        })
        .map_err(|e| sig.explain(e))?
        .result
    };
    Ok((*result != Ty::PyObject).then(|| result.clone()))
  }

  // Check a declared method at the conversion site. Attribute lookup belongs
  // in the adapter so descriptors, monkey patches and exceptions are observed
  // only when an algorithm actually calls the operation.
  pub(in crate::check) fn python_requirement(
    &mut self,
    receiver: &Ty,
    name: &Ident,
    role: Option<InterfaceRole>,
    signature: &Ty,
  ) -> Result<Reg> {
    let Ty::Function(params, result) = signature else {
      unreachable!()
    };
    let span = name.span;
    let host = self.env.transparent.host_type(signature, span)?;
    let Ty::Function(inputs, output) = host.as_ref() else {
      unreachable!()
    };
    callables::validate(inputs, output, span)?;
    let env = self.env;
    let declared = self.python_requirement_signature(receiver, name, role, signature)?;
    let accepts = |a: &str, b: &str| env.python.accepts(env.scopes, span, a, b);
    let mut inputs = Vec::new();
    if let Some(sig) = &declared {
      let selected = sig
        .requirement(params, span, accepts)
        .map_err(|error| sig.explain(error))?;
      let actual = selected.result;
      if actual != result.as_ref()
        && *actual != Ty::PyObject
        && !matches!(result.as_ref(), Ty::NoneType | Ty::PyObject)
        && !matches!(
          (actual, result.as_ref()),
          (Ty::Int, Ty::I32) | (Ty::I32, Ty::Int)
        )
        && !actual.widens_python_to(result)
        && !actual.python_subclass_of(result, accepts)
      {
        return Err(sig.explain(span.error(format!(
          "expected method `{}` to return {result}, found {actual}",
          name.value
        ))));
      }
      inputs = selected.inputs;
    }
    let mut b = Builder::new(env, self.generated, &[], None);
    b.next = params.len() as Reg + 2;
    let mut args = Vec::with_capacity(params.len());
    for (i, ty) in params.iter().enumerate() {
      let value = Value {
        reg: i as Reg + 2,
        ty: ty.clone(),
      };
      let arg = b
        .python_input(value, inputs.get(i).copied(), span)
        .map_err(|error| match &declared {
          Some(sig) => sig.explain(error),
          None => error,
        })?;
      args.push(b.host_argument(arg, span)?);
    }
    // Python operators consult the class, even when an instance shadows
    // the special method. Invoke the operation itself on every call.
    let value = match role {
      Some(InterfaceRole::GetItem) => b.python_index(1, args.pop().unwrap()),
      Some(InterfaceRole::Len) => {
        let builtins = b.python_value(PythonOp::Imported("builtins".into()));
        let length = b.python_value(PythonOp::Attribute(builtins.reg, "len".into()));
        b.python_value(PythonOp::Call {
          function: length.reg,
          args: vec![PythonArg {
            reg: 1,
            ty: receiver.clone(),
          }],
          keywords: vec![],
        })
      }
      None => {
        let function = b.python_value(PythonOp::Attribute(1, name.value.clone()));
        b.python_value(PythonOp::Call {
          function: function.reg,
          args,
          keywords: vec![],
        })
      }
    };
    let output = if **result == Ty::NoneType {
      b.unit()
    } else {
      b.python_return(value, result, &name.value, span)?
    };
    let adapter = b.finish_requirement(
      receiver,
      signature,
      format!("$interface_{}_", name.value),
      output,
      span,
    );
    let id = self.env.functions.len() + self.generated.functions.len();
    self.generated.functions.push(adapter);
    Ok(self.op(Op::Closure(id, vec![])))
  }
}
