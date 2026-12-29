//! Share the checked Python invocation between explicit ascriptions and
//! host entry points. Neither form needs to inspect a Python signature.

use super::*;
use crate::{Diagnostic, resolve::pyi};
use std::{borrow::Cow, collections::BTreeMap};

const ADAPTER: &str = "$python_callable";

pub(crate) fn result_op(value: Reg, ty: &Ty, name: &str) -> Option<Op> {
  let message = match ty {
    Ty::NoneType => format!("{name} must return None"),
    Ty::PyObject => return None,
    Ty::I32 => format!("{name} must return an exact Python int for Goo i32"),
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
  if !pyi::checked_value(result) {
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
  // A callback used for its effects can return any Python value.
  let check = if *result == Ty::NoneType {
    Some(Op::Unit)
  } else {
    result_op(value, result, "Python callable")
  };
  if let Some(check) = check {
    value += 1;
    body.push(Inst::Set(value, check));
  }
  body.push(Inst::Return(value));
  Function {
    name: ADAPTER.into(),
    span,
    public: false,
    target: None,
    kernel: false,
    kernel_options: Default::default(),
    parameter_labels: Vec::new(),
    python_defaults: Default::default(),
    python_method: false,
    python_error_formats: vec![],
    result_slots: vec![],
    hints: Default::default(),
    params: params.to_vec(),
    result: result.clone(),
    locals: value + 1,
    body,
  }
}

pub(crate) type Inputs = BTreeMap<Ty, usize>;

// Only a single callback paired with None has an unambiguous tag.
// This is a host parameter rule, not a general Python value conversion.
pub(crate) fn optional(ty: &Ty) -> Option<(&Ty, u8)> {
  let Ty::Union(members) = ty else {
    return None;
  };
  match members.as_slice() {
    [f @ Ty::Function(..), Ty::NoneType] => Some((f, 0)),
    [Ty::NoneType, f @ Ty::Function(..)] => Some((f, 1)),
    _ => None,
  }
}

pub(crate) fn payload(ty: &Ty) -> &Ty {
  optional(ty).map_or(ty, |(function, _)| function)
}

// Add host-only functions after linking. Goo calls and portable targets
// continue to receive their normal closures without a Python dependency.
pub(crate) fn prepare(program: &Program) -> (Cow<'_, Program>, Inputs) {
  let mut prepared = Cow::Borrowed(program);
  let mut inputs = Inputs::new();
  // The checker interns explicit $ ascriptions by signature. Reuse
  // their linked IDs so the host checks every returned adapter's
  // captured reference, regardless of where the closure originated.
  let linked: Inputs = program
    .functions
    .iter()
    .enumerate()
    .filter(|(_, f)| f.name.starts_with(ADAPTER))
    .map(|(id, f)| (Ty::function(f.params.clone(), f.result.clone()), id))
    .collect();
  for f in program
    .functions
    .iter()
    .filter(|f| f.python_export() && !f.kernel)
  {
    for ty in &f.params {
      let ty = payload(ty);
      let Ty::Function(params, result) = ty else {
        continue;
      };
      if inputs.contains_key(ty) || validate(params, result, f.span).is_err() {
        continue;
      }
      if let Some(&id) = linked.get(ty) {
        inputs.insert(ty.clone(), id);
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
