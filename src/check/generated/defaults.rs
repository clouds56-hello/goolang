//! Reserve a private function for each parameter initializer before checking
//! any expressions. A default can therefore call another declaration with
//! defaults, including a mutually recursive or forward reference.

use super::*;

pub(super) struct Initializer {
  index: usize,
  inputs: Vec<usize>,
}

impl Generated {
  pub(in crate::check) fn python_defaults(
    &self,
    env: &Environment<'_>,
    id: usize,
  ) -> Vec<crate::ir::PythonDefault> {
    let sig = &env.functions[id];
    if !sig.public || !sig.python_defaults {
      return vec![];
    }
    (sig.required()..sig.params.len())
      .map(|slot| {
        let init = &self.defaults[&(id, slot)];
        crate::ir::PythonDefault {
          function: env.functions.len() + init.index,
          inputs: init.inputs.clone(),
        }
      })
      .collect()
  }

  pub(in crate::check) fn with_defaults(env: &Environment<'_>) -> Result<Self> {
    let mut generated = Self::default();
    let callbacks = references::Callbacks::new(env);
    for (id, sig) in env.functions.iter().enumerate() {
      if sig.defaults.is_empty() {
        continue;
      }
      let mut earlier = BTreeMap::new();
      let mut names = sig.bindings.iter().copied().peekable();
      for slot in 0..sig.params.len() {
        if let Some(ParameterDefault::Expression(expr)) = sig.default_at(slot) {
          let inputs = references::parameters(expr, &earlier, &callbacks);
          let index = generated.functions.len();
          generated.functions.push(Function {
            name: "$default".into(),
            span: expr.span,
            public: false,
            kernel: false,
            kernel_options: Default::default(),
            parameter_labels: vec![],
            python_defaults: vec![],
            python_raises: false,
            params: inputs.iter().map(|&i| sig.params[i].clone()).collect(),
            result: sig.params[slot].clone(),
            locals: 0,
            body: vec![],
          });
          generated
            .defaults
            .insert((id, slot), Initializer { index, inputs });
        }
        while let Some((_, name)) = names.next_if(|(i, _)| *i == slot) {
          earlier.insert(name.value.as_str(), slot);
        }
      }
    }

    for (id, slot) in generated.defaults.keys().copied().collect::<Vec<_>>() {
      let sig = &env.functions[id];
      let Some(ParameterDefault::Expression(expr)) = sig.default_at(slot) else {
        unreachable!("only expressions have initializer functions")
      };
      let result = &sig.params[slot];
      let mut b = Builder::new(env, &mut generated, sig.generics, Some(result.clone()));
      let initializer = &b.generated.defaults[&(id, slot)];
      let index = initializer.index;
      // An initializer can read several names projected from one argument.
      let inputs = initializer.inputs.clone();
      b.bind_parameters(inputs.iter().map(|&i| (sig.patterns[i], &sig.params[i])))?;
      let value = b.expr_at(expr, Hint::Value(Some(result)), true)?;
      if value.ty != Ty::Never {
        b.emit(Inst::Return(value.reg));
      }
      let function = &mut b.generated.functions[index];
      function.locals = b.next;
      function.body = b.code;
    }
    Ok(generated)
  }
}

impl Builder<'_, '_> {
  pub(in crate::check) fn default_value(&mut self, id: usize, slot: usize, regs: &[Reg]) -> Reg {
    let helper = &self.generated.defaults[&(id, slot)];
    // A checked constant word or a previously evaluated input needs no
    // new call. Inspect the lowered body so that conversions, allocations
    // and effects always stay intact. An unfinished forward reference
    // simply uses its reserved function.
    match self.generated.functions[helper.index].body.as_slice() {
      [Inst::Return(input)] if *input > 0 => return regs[helper.inputs[*input as usize - 1]],
      [Inst::Set(dst, value), Inst::Return(result)] if dst == result => match value {
        Op::Unit => return self.op(Op::Unit),
        Op::Bool(b) => return self.op(Op::Bool(*b)),
        Op::Int(n) => return self.op(Op::Int(*n)),
        _ => (),
      },
      _ => (),
    }
    let function = self.env.functions.len() + helper.index;
    let args = helper.inputs.iter().map(|&i| regs[i]).collect();
    self.op(Op::Call(function, args))
  }
}
