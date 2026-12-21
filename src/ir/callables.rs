//! Share the checked Python invocation between explicit ascriptions and
//! host entry points. Neither form needs to inspect a Python signature.

use super::*;
use crate::{Diagnostic, resolve::pyi};
use std::{borrow::Cow, collections::BTreeMap};

pub(crate) fn result_op(value: Reg, ty: &Ty, name: &str) -> Option<Op> {
  let message = match ty {
    Ty::Unit => return Some(Op::Unit),
    Ty::PyObject => return None,
    Ty::I32 => format!("{name} must return an exact Python int for Goo i32"),
    Ty::NoneType => format!("{name} must return None"),
    ty if ty.is_python() => format!("{name} must return {ty}"),
    Ty::List(_) | Ty::Tuple(_) | Ty::Dict(..) | Ty::Union(_) => {
      format!("{name} must return {ty}")
    }
    _ => format!("{name} must return an exact Python {ty}"),
  };
  Some(Op::Python(Box::new(PythonOp::Checked {
    value,
    ty: ty.clone(),
    message,
  })))
}

pub(crate) fn validate(params: &[Ty], result: &Ty, span: Span) -> Result<(), Diagnostic> {
  for ty in params {
    pyi::argument(ty, span)?;
  }
  if *result != Ty::Unit && !pyi::checked_value(result) {
    return Err(span.error(format!("unsupported Python callable result `{result}`")));
  }
  Ok(())
}

// Slot one of the closure holds the already checked Python reference.
// Registers 1..=arity are the original Goo arguments to the closure.
pub(crate) fn adapter(params: &[Ty], result: &Ty, span: Span) -> Function {
  let args = params
    .iter()
    .enumerate()
    .map(|(i, ty)| PythonArg {
      reg: i as Reg + 1,
      ty: ty.clone(),
    })
    .collect();
  let function = params.len() as Reg + 1;
  let call = PythonOp::Call {
    function,
    args,
    keywords: Vec::new(),
  };
  let mut value = function + 1;
  let mut body = vec![
    Inst::Set(function, Op::Field(0, 1)),
    Inst::Set(value, Op::Python(Box::new(call))),
  ];
  if let Some(check) = result_op(value, result, "Python callable") {
    value += 1;
    body.push(Inst::Set(value, check));
  }
  body.push(Inst::Return(value));
  Function {
    name: "$python_callable".into(),
    span,
    public: false,
    kernel: false,
    kernel_options: Default::default(),
    parameter_labels: Vec::new(),
    python_defaults: Default::default(),
    python_raises: false,
    params: params.to_vec(),
    result: result.clone(),
    locals: value + 1,
    body,
  }
}

pub(crate) type Inputs = BTreeMap<Ty, usize>;

// Add host-only functions after linking. Goo calls and portable targets
// continue to receive their normal closures without a Python dependency.
pub(crate) fn prepare(program: &Program) -> (Cow<'_, Program>, Inputs) {
  let mut prepared = Cow::Borrowed(program);
  let mut inputs = Inputs::new();
  for f in program.functions.iter().filter(|f| f.public && !f.kernel) {
    for ty in &f.params {
      let Ty::Function(params, result) = ty else {
        continue;
      };
      if inputs.contains_key(ty) || validate(params, result, f.span).is_err() {
        continue;
      }
      let host = prepared.to_mut();
      host.python_imports.get_or_insert_with(Default::default);
      let id = host.functions.len();
      let mut function = adapter(params, result, f.span);
      function.name.push_str(&id.to_string());
      host.functions.push(function);
      inputs.insert(ty.clone(), id);
    }
  }
  (prepared, inputs)
}
