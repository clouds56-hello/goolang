//! Reserve a private function for each parameter initializer before checking
//! any expressions. A default can therefore call another declaration with
//! defaults, including a mutually recursive or forward reference.

use super::*;
use crate::{
  ir::{PythonDefault, PythonDefaults},
  resolve::Signature,
};

pub(super) struct Initializer {
  index: usize,
  inputs: Vec<usize>,
  fields: Vec<String>,
}

impl Generated {
  pub(in crate::check) fn python_defaults(
    &self,
    env: &Environment<'_>,
    id: usize,
  ) -> PythonDefaults {
    let sig = &env.functions[id];
    if !(sig.public || sig.class_method()) || !sig.python_defaults {
      return PythonDefaults::None;
    }
    if let Some(&index) = self.bound_entries.get(&id) {
      return PythonDefaults::Bound {
        entry: env.functions.len() + index,
        count: sig.defaults.len(),
      };
    }
    PythonDefaults::Initializers(
      (sig.required()..sig.params.len())
        .map(|slot| {
          let init = &self.defaults[&(id, slot)];
          PythonDefault {
            function: env.functions.len() + init.index,
            inputs: init.inputs.clone(),
          }
        })
        .collect(),
    )
  }

  pub(in crate::check) fn finish_bindings(
    &mut self,
    declared: usize,
    id: usize,
    f: &mut Function,
    bounds: usize,
  ) {
    let Some(&index) = self.bound_entries.get(&id) else {
      return;
    };
    let entry = &mut self.functions[index];
    entry.locals = f.locals;
    entry.body = std::mem::take(&mut f.body);
    entry.hints = std::mem::take(&mut f.hints);
    let n = f.params.len() as Reg;
    let present = n + 1;
    let mut args = (1..=n).collect::<Vec<_>>();
    args.resize(entry.params.len(), present);
    f.body.push(Inst::Set(present, Op::Bool(true)));
    let mut dest = present + 1;
    let call = if bounds == 0 {
      Op::Call(declared + index, args)
    } else {
      let mut captures = Vec::with_capacity(bounds);
      for slot in 1..=bounds as Reg {
        f.body.push(Inst::Set(dest, Op::Field(0, slot)));
        captures.push(dest);
        dest += 1;
      }
      f.body
        .push(Inst::Set(dest, Op::Closure(declared + index, captures)));
      dest += 1;
      Op::Invoke(dest - 1, args)
    };
    f.body.push(Inst::Set(dest, call));
    f.body.push(Inst::Return(dest));
    f.locals = dest + 1;
  }

  pub(in crate::check) fn with_defaults(
    env: &Environment<'_>,
    helpers: Option<requirements::HelperEvidence>,
    inspect: bool,
  ) -> Result<Self> {
    let mut generated = Self {
      inspection: inspect.then(Box::default),
      inference: helpers.is_none().then(|| requirements::Inference::new(env)),
      helper_evidence: helpers.unwrap_or_default(),
      ..Self::default()
    };
    let callbacks = references::Callbacks::new(env);
    for (id, sig) in env.functions.iter().enumerate() {
      if sig.defaults.is_empty() {
        continue;
      }
      let mut earlier = BTreeMap::new();
      let mut consumed = std::collections::BTreeSet::new();
      let mut share_fields = false;
      let mut names = sig.bindings.iter().copied().peekable();
      for slot in 0..sig.params.len() {
        if let Some(ParameterDefault::Expression(expr)) = sig.default_at(slot) {
          let inputs = references::parameters(expr, &earlier, &callbacks);
          share_fields |= inputs.iter().any(|i| consumed.contains(i));
          let index = generated.functions.len();
          generated.functions.push(Function {
            name: "$default".into(),
            span: expr.span,
            public: false,
            target: None,
            kernel: false,
            kernel_options: Default::default(),
            parameter_labels: vec![],
            python_defaults: Default::default(),
            python_method: false,
            python_error_formats: vec![],
            result_slots: vec![],
            hints: Default::default(),
            params: inputs.iter().map(|&i| sig.params[i].clone()).collect(),
            result: sig.params[slot].clone(),
            locals: 0,
            body: vec![],
          });
          generated.defaults.insert(
            (id, slot),
            Initializer {
              index,
              inputs,
              fields: vec![],
            },
          );
        }
        if env.scopes.python_imports.is_some()
          && !matches!(sig.patterns[slot].value, PatternKind::Bind(..))
        {
          let b = Builder::new(env, &mut generated, sig.generics, None);
          if b.consumes_python(&sig.params[slot], sig.patterns[slot])? {
            consumed.insert(slot);
          }
        }
        while let Some((_, name)) = names.next_if(|(i, _)| *i == slot) {
          earlier.insert(name.value.as_str(), slot);
        }
      }
      if share_fields {
        // The combined entry receives absent values as placeholders,
        // which cannot cross a typed function boundary.
        if sig.target.is_some() {
          return Err(
            sig
              .name
              .span
              .error("a target function default cannot reuse a destructured Python input")
              .help("Destructure the input in a host wrapper and pass the fields explicitly."),
          );
        }
        // The private entry accepts one presence bit per default.
        // Full-arity calls still have the source function's usual ABI.
        let mut params = sig.params.clone();
        params.extend(std::iter::repeat_n(Ty::Bool, sig.defaults.len()));
        generated
          .bound_entries
          .insert(id, generated.functions.len());
        generated.functions.push(Function {
          name: "$bindings".into(),
          span: sig.name.span,
          public: false,
          target: None,
          kernel: false,
          kernel_options: Default::default(),
          parameter_labels: vec![],
          python_defaults: Default::default(),
          python_method: false,
          python_error_formats: vec![],
          result_slots: vec![],
          hints: Default::default(),
          params,
          result: sig.result.clone(),
          locals: 0,
          body: vec![],
        });
      }
    }

    for (id, slot) in generated.defaults.keys().copied().collect::<Vec<_>>() {
      generated.source(id);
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
      if b.generated.bound_entries.contains_key(&id) {
        let mut fields = vec![];
        let mut params = vec![];
        for i in inputs {
          for (name, ty) in b.initializer_bindings(&sig.params[i], sig.patterns[i])? {
            fields.push(name.local_key().into_owned());
            params.push(ty.clone());
            let reg = b.new_reg();
            b.bind(name, Value { reg, ty }, false);
          }
        }
        b.generated.functions[index].params = params;
        b.generated.defaults.get_mut(&(id, slot)).unwrap().fields = fields;
      } else {
        b.bind_parameters(inputs.iter().map(|&i| (sig.patterns[i], &sig.params[i])))?;
      }
      b.bind_bounds(sig);
      let value = b.expr_at(expr, Hint::Value(Some(result)), true)?;
      if value.ty != Ty::Never {
        b.emit(Inst::Return(value.reg));
      }
      let function = &mut b.generated.functions[index];
      function.locals = b.next;
      function.body = b.code;
      function.hints = b.hints;
    }
    Ok(generated)
  }
}

impl Builder<'_, '_> {
  pub(in crate::check) fn bind_inputs(&mut self, id: usize, sig: &Signature<'_>) -> Result<()> {
    if sig.class_method() && !sig.static_method() {
      self.python_owner = sig.params[0].python_class().map(ToString::to_string);
    }
    if !self.generated.bound_entries.contains_key(&id) {
      self.bind_parameters(sig.patterns.iter().copied().zip(&sig.params))?;
      self.bind_bounds(sig);
      return Ok(());
    }
    let flags = 1 + sig.params.len() as Reg;
    self.next = flags + sig.defaults.len() as Reg;
    let tables = self.bind_bounds(sig);
    for (slot, ty) in sig.params.iter().enumerate() {
      let reg = 1 + slot as Reg;
      if let Some(helper) = self.generated.defaults.get(&(id, slot)) {
        let present = flags + (slot - sig.required()) as Reg;
        let args = helper
          .fields
          .iter()
          .map(|key| self.vars[key].value.reg)
          .collect();
        let init = self.call_with_tables(self.env.functions.len() + helper.index, &tables, args);
        self.emit(Inst::If(present, vec![], vec![Inst::Set(reg, init)]));
      }
      let value = Value {
        reg,
        ty: ty.clone(),
      };
      self.hints.record(reg, ty);
      self.bind_pattern(sig.patterns[slot], traversal::Row::Item(value))?;
    }
    Ok(())
  }

  pub(in crate::check) fn bound_call(&mut self, id: usize, args: &mut Vec<Reg>) -> usize {
    let Some(&index) = self.generated.bound_entries.get(&id) else {
      return id;
    };
    let sig = &self.env.functions[id];
    let present = self.op(Op::Bool(true));
    let missing = self.op(Op::Bool(false));
    for slot in sig.required()..sig.params.len() {
      if args[slot] == 0 {
        args[slot] = self.op(Op::Unit);
        args.push(missing);
      } else {
        args.push(present);
      }
    }
    self.env.functions.len() + index
  }

  pub(in crate::check) fn default_value(
    &mut self,
    id: usize,
    slot: usize,
    regs: &[Reg],
    tables: &[Reg],
  ) -> Reg {
    if self.generated.result_probe.is_some() || self.generated.bound_entries.contains_key(&id) {
      // This slot is filled after binding the earlier arguments.
      return 0;
    }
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
    let call = self.call_with_tables(function, tables, args);
    self.op(call)
  }
}
