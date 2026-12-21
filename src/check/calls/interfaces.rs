//! An interface value stores its original receiver in slot zero and one
//! unbound callable per requirement. Selection never needs a runtime type
//! lookup. An interface with fewer operations can reuse the same callables.

use super::*;
use crate::types::infer;

impl Builder<'_, '_> {
  pub(in crate::check) fn required_method(
    &self,
    ty: &Ty,
    name: &Ident,
  ) -> Result<Option<(usize, Ty)>> {
    self
      .env
      .interface_method(self.bound_contract(ty).unwrap_or(ty), name)
  }

  // Open interface arguments can be determined by a single known method
  // signature. Do not probe a live receiver or guess between overloads.
  pub(in crate::check) fn infer_interface(
    &self,
    formal: &Ty,
    receiver: &Ty,
    bound: &mut Substitution,
    span: Span,
  ) -> Result<()> {
    let Ty::Interface(key, args) = formal else {
      return Ok(());
    };
    if let Ty::Interface(owner, _) = receiver
      && owner == key
    {
      infer(formal, receiver, bound);
      return Ok(());
    }
    for requirement in &self.env.interfaces[key.as_str()] {
      let name = span.at(requirement.name.value.clone());
      let signature = requirement.specialize(args, span)?;
      if !signature.has_param() {
        continue;
      }
      let actual = if let Some((_, method)) = self.required_method(receiver, &name)? {
        method
      } else if let Some(methods) = self.method_targets(receiver, &name, &[])?
        && methods.fixed()
      {
        methods
          .reference(self, &name, Reference::BoundMethod, Hint::Value(None))?
          .ty
      } else {
        if receiver.is_python()
          && let Some(sig) = self
            .env
            .python
            .method(self.env.scopes, receiver, &name, || None)
          && !sig.overloaded()
          && sig.result != Ty::PyObject
          && let Ty::Function(_, result) = &signature
        {
          infer(result, &sig.result, bound);
        }
        continue;
      };
      infer(&signature, &actual, bound);
    }
    Ok(())
  }

  pub(in crate::check) fn interface_value(
    &mut self,
    value: Value,
    target: &Ty,
    span: Span,
  ) -> Result<Value> {
    let Ty::Interface(key, args) = target else {
      unreachable!()
    };
    let methods = &self.env.interfaces[key.as_str()];
    let mut fields = Vec::with_capacity(1 + methods.len());
    let project = matches!(value.ty, Ty::Interface(..));
    fields.push(if project {
      self.op(Op::Field(value.reg, 0))
    } else {
      value.reg
    });
    for requirement in methods {
      // Visibility and Python declarations belong to the coercion site.
      let name = span.at(requirement.name.value.clone());
      let signature = requirement.specialize(args, span)?;
      let method = if project {
        let Some((index, actual)) = self.required_method(&value.ty, &name)? else {
          return Err(missing(&value.ty, target, &name, &signature));
        };
        check_signature(&value.ty, target, &name, &signature, &actual)?;
        self.op(Op::Field(value.reg, 1 + index as u32))
      } else {
        self.requirement_callable(&value.ty, target, &name, &signature)?
      };
      fields.push(method);
    }
    Ok(self.value(target.clone(), Op::Pack(fields)))
  }

  pub(super) fn requirement_callable(
    &mut self,
    receiver: &Ty,
    target: &Ty,
    name: &Ident,
    signature: &Ty,
  ) -> Result<Reg> {
    if receiver.is_python() {
      return self.python_requirement(receiver, name, signature);
    }
    if let Some((slot, actual)) = self.required_method(receiver, name)? {
      check_signature(receiver, target, name, signature, &actual)?;
      return Ok(
        self
          .unbound_requirement(receiver, slot, actual, name.span)?
          .reg,
      );
    }
    let Some(methods) = self.method_targets(receiver, name, &[])? else {
      return Err(missing(receiver, target, name, signature));
    };
    let choice = methods.reference(
      self,
      name,
      Reference::BoundMethod,
      Hint::Value(Some(signature)),
    )?;
    check_signature(receiver, target, name, signature, &choice.ty)?;
    self.selected_operation(&choice, name.span)
  }

  fn dispatch(&mut self, value: &Value, slot: usize, span: Span) -> Result<(Reg, Reg)> {
    if let Ty::Param(index) = value.ty {
      return Ok((value.reg, self.bound_operation(index, slot, span)?));
    }
    let receiver = self.op(Op::Field(value.reg, 0));
    let method = self.op(Op::Field(value.reg, 1 + slot as u32));
    Ok((receiver, method))
  }

  pub(super) fn interface_call(&mut self, value: &Value, call: &Call<'_>) -> Result<Option<Value>> {
    let Some((slot, signature)) = self.required_method(&value.ty, call.name)? else {
      return Ok(None);
    };
    if !call.types.is_empty() || !call.labels.is_empty() {
      return Err(
        call
          .name
          .span
          .error("interface methods accept positional arguments only"),
      );
    }
    let Ty::Function(params, result) = signature else {
      unreachable!()
    };
    let (_, args) = call.split().unwrap();
    arity(call.span, args.len(), params.len())?;
    let (receiver, method) = self.dispatch(value, slot, call.name.span)?;
    let mut regs = vec![receiver];
    for (arg, ty) in args.iter().zip(&params) {
      regs.push(self.expr(arg, Some(ty))?.reg);
    }
    Ok(Some(self.value(*result, Op::Invoke(method, regs))))
  }

  // A saved method keeps its receiver alive independently of the interface
  // variable. Calls through the interface itself need no bound closure.
  pub(in crate::check) fn bound_requirement(
    &mut self,
    value: Value,
    slot: usize,
    signature: Ty,
    span: Span,
  ) -> Result<Value> {
    let (receiver, method) = self.dispatch(&value, slot, span)?;
    Ok(self.interface_forwarder(signature, None, vec![receiver, method], span))
  }

  pub(super) fn unbound_requirement(
    &mut self,
    receiver: &Ty,
    slot: usize,
    signature: Ty,
    span: Span,
  ) -> Result<Value> {
    let Ty::Function(mut params, result) = signature else {
      unreachable!()
    };
    params.insert(0, receiver.clone());
    let ty = Ty::Function(params, result);
    if let Ty::Param(index) = receiver {
      let reg = self.bound_operation(*index, slot, span)?;
      return Ok(Value { reg, ty });
    }
    Ok(self.interface_forwarder(ty, Some(slot), vec![], span))
  }

  // A bound method reads two captures. A contextual callback receives
  // an interface as its first input and selects the operation on each call.
  pub(super) fn interface_forwarder(
    &mut self,
    signature: Ty,
    slot: Option<usize>,
    captures: Vec<Reg>,
    span: Span,
  ) -> Value {
    let Ty::Function(params, result) = &signature else {
      unreachable!()
    };
    let (name, base, raw, method, start) = match slot {
      Some(i) => (format!("$interface_method_{i}_"), 1, 0, 1 + i as u32, 2),
      None => ("$bound_interface".to_owned(), 0, 1, 2, 1),
    };
    let first = params.len() as Reg + 1;
    let inputs = std::iter::once(first).chain(start..first).collect();
    let adapter = Function {
      name,
      span,
      public: false,
      kernel: false,
      kernel_options: Default::default(),
      parameter_labels: vec![],
      python_defaults: Default::default(),
      python_method: false,
      python_raises: false,
      params: params.clone(),
      result: result.as_ref().clone(),
      locals: first + 3,
      body: vec![
        Inst::Set(first, Op::Field(base, raw)),
        Inst::Set(first + 1, Op::Field(base, method)),
        Inst::Set(first + 2, Op::Invoke(first + 1, inputs)),
        Inst::Return(first + 2),
      ],
    };
    let id = self.generated.prelude_adapter(signature.clone(), adapter);
    self.value(
      signature,
      Op::Closure(self.env.functions.len() + id, captures),
    )
  }
}

fn missing(receiver: &Ty, target: &Ty, name: &Ident, signature: &Ty) -> Diagnostic {
  name.span.error(format!(
    "{receiver} does not satisfy {target}: missing receiver method `{}` of type {signature}",
    name.value
  ))
}

fn check_signature(
  receiver: &Ty,
  target: &Ty,
  name: &Ident,
  expected: &Ty,
  actual: &Ty,
) -> Result<()> {
  if expected != actual {
    return Err(name.span.error(format!(
      "{receiver} does not satisfy {target}: expected method `{}` of type {expected}, found {actual}",
      name.value
    )));
  }
  Ok(())
}
