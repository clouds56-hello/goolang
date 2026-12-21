//! Live receiver calls through a structural interface.

use super::*;

impl Builder<'_, '_> {
  // Check a declared method at the conversion site. Attribute lookup belongs
  // in the adapter so descriptors, monkey patches and exceptions are observed
  // only when an algorithm actually calls the operation.
  pub(in crate::check) fn python_requirement(
    &mut self,
    receiver: &Ty,
    name: &Ident,
    signature: &Ty,
  ) -> Result<Reg> {
    let Ty::Function(params, result) = signature else {
      unreachable!()
    };
    let span = name.span;
    callables::validate(params, result, span)?;
    let env = self.env;
    let declared = match env.python.attribute(env.scopes, receiver, name) {
      Some(ty) if ty.is_python() => env.python.invoke(env.scopes, &ty, span),
      Some(ty) => {
        return Err(span.error(format!(
          "cannot call Python attribute `{}` of type `{ty}`",
          name.value
        )));
      }
      None => env.python.method(env.scopes, receiver, name, || None),
    };
    let accepts = |a: &str, b: &str| env.python.accepts(env.scopes, span, a, b);
    let mut inputs = Vec::new();
    if let Some(sig) = &declared {
      let selected = sig
        .requirement(params, span, accepts)
        .map_err(|error| sig.explain(error))?;
      let actual = selected.result;
      if actual != result.as_ref()
        && *actual != Ty::PyObject
        && !matches!(result.as_ref(), Ty::Unit | Ty::PyObject)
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
    let function = b.python_value(PythonOp::Attribute(1, name.value.clone()));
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
      args.push(PythonArg {
        reg: arg.reg,
        ty: arg.ty,
      });
    }
    let value = b.python_value(PythonOp::Call {
      function: function.reg,
      args,
      keywords: vec![],
    });
    let output = b.python_return(value, result, &name.value);
    b.emit(Inst::Return(output.reg));
    let adapter = Function {
      name: format!("$interface_{}_", name.value),
      span,
      public: false,
      kernel: false,
      kernel_options: Default::default(),
      parameter_labels: vec![],
      python_defaults: Default::default(),
      python_method: false,
      python_raises: false,
      params: std::iter::once(receiver.clone())
        .chain(params.iter().cloned())
        .collect(),
      result: result.as_ref().clone(),
      locals: b.next,
      body: b.code,
    };
    let id = self.env.functions.len() + self.generated.functions.len();
    self.generated.functions.push(adapter);
    Ok(self.op(Op::Closure(id, vec![])))
  }
}
