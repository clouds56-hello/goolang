//! A named call may mention a callback before the value supplying its
//! parameter type. Only look ahead at earlier declaration slots. Reuse the
//! type preview budget across all the arguments of one call.

use super::*;

pub(in crate::check) struct ArgumentHints<'a> {
  inputs: &'a [&'a Expr],
  formal: &'a [Ty],
  slots: &'a [usize],
  sources: Vec<usize>,
  next: usize,
  remaining: usize,
}

// A gap left for a default has no source expression and supplies no evidence.
fn declaration_order(slots: &[usize], count: usize) -> Vec<usize> {
  let mut sources: Vec<_> = (0..count).collect();
  if !slots.is_empty() {
    sources.sort_unstable_by_key(|&i| slots[i]);
  }
  sources
}

impl<'a> ArgumentHints<'a> {
  pub(in crate::check) fn new(
    inputs: &'a [&'a Expr],
    formal: &'a [Ty],
    slots: &'a [usize],
  ) -> Self {
    let sources = declaration_order(slots, inputs.len());
    Self {
      inputs,
      formal,
      slots,
      sources,
      next: 0,
      remaining: EVIDENCE_LIMIT,
    }
  }

  pub(in crate::check) fn before(
    &mut self,
    builder: &Builder<'_, '_>,
    source: usize,
    bound: &mut Substitution,
  ) {
    let end = self.slots[source];
    if self.remaining == 0 {
      return;
    }
    let mut preview = Preview::new(builder);
    preview.remaining = self.remaining;
    let scope = Scope::new();
    while let Some(&other) = self.sources.get(self.next) {
      if self.slots[other] >= end {
        break;
      }
      self.next += 1;
      if other <= source {
        continue;
      }
      preview.argument_evidence(&self.formal[other], self.inputs[other], &scope, bound, None);
    }
    self.remaining = preview.remaining;
  }
}

impl Preview<'_, '_, '_> {
  pub(super) fn pipe_result(&mut self, arg: &Expr, rhs: &Expr, locals: &Scope<'_>) -> Option<Ty> {
    use ExprKind as E;
    if let E::NamedCall(call) = &rhs.value {
      return self.named_result(call, Some(arg), locals);
    }
    let (callee, args) = match &rhs.value {
      E::Call(callee, args) => (callee.as_ref(), args.as_slice()),
      _ => (rhs, &[][..]),
    };
    let (callee, types) = match &callee.value {
      E::Specialize(base, types) => (base.as_ref(), types.as_slice()),
      _ => (callee, &[][..]),
    };
    match &callee.value {
      E::Var(name) => self.call(name, types, Some(arg), args, locals),
      E::Field(base, name) => {
        let Ty::Function(params, result) = self.member_type(base, name, types, Some(locals))?
        else {
          return None;
        };
        (params.len() == 1 + args.len()).then_some(*result)
      }
      E::Variant(path, name) => {
        if let Some(builtin) = self.builder.env.builtin_member(path, name) {
          return (path.args.is_empty() && types.is_empty() && builtin.accepts(1 + args.len()))
            .then(|| builtin.result());
        }
        let targets = self.builder.associated_targets(path, name, types).ok()??;
        self.target_result(name, targets, Some(arg), args, &[], locals)
      }
      _ => None,
    }
  }

  pub(super) fn named_result(
    &mut self,
    call: &NamedCall,
    prefix: Option<&Expr>,
    locals: &Scope<'_>,
  ) -> Option<Ty> {
    use ExprKind as E;
    let (callee, types) = match &call.callee.value {
      E::Specialize(base, types) => (base.as_ref(), types.as_slice()),
      _ => (&call.callee, &[][..]),
    };
    let (name, prefix) = match &callee.value {
      E::Var(name) if self.variable(name, locals).is_none() => (name, prefix),
      E::Field(base, name) if prefix.is_none() => {
        return self.dot_result(
          name,
          base,
          types,
          &call.positional,
          &call.named,
          Some(locals),
        );
      }
      E::Variant(path, name) => {
        let targets = self.builder.associated_targets(path, name, types).ok()??;
        return self.target_result(name, targets, prefix, &call.positional, &call.named, locals);
      }
      _ => return None,
    };
    self.declared_result(name, types, prefix, &call.positional, &call.named, locals)
  }

  pub(super) fn declared_result(
    &mut self,
    name: &Ident,
    types: &[Type],
    prefix: Option<&Expr>,
    args: &[Expr],
    named: &[(Ident, Expr)],
    locals: &Scope<'_>,
  ) -> Option<Ty> {
    let targets = self.builder.function_targets(name, types).ok()?;
    self.target_result(name, targets, prefix, args, named, locals)
  }

  pub(super) fn target_result(
    &mut self,
    name: &Ident,
    targets: calls::Targets<'_>,
    prefix: Option<&Expr>,
    args: &[Expr],
    named: &[(Ident, Expr)],
    locals: &Scope<'_>,
  ) -> Option<Ty> {
    let count = usize::from(prefix.is_some()) + args.len() + named.len();
    self.remaining = self.remaining.checked_sub(count + targets.choices.len())?;
    let mut inputs: Vec<_> = prefix.into_iter().chain(args).collect();
    let mut found = None;
    for target in &targets.choices {
      let sig = &self.builder.env.functions[target.id];
      if !sig.accepts_count(count) {
        continue;
      }
      if !named.is_empty() || count < sig.params.len() {
        self.remaining = self.remaining.checked_sub(sig.params.len())?;
      }
      let Ok((slots, _)) = sig.argument_slots(name, &inputs, named, 0, name.span) else {
        continue;
      };
      if found.replace((target, slots)).is_some() {
        // Never speculate about the winning overload from argument types.
        return None;
      }
    }
    let (target, slots) = found?;
    if !target.result.has_param() {
      return Some(target.result.as_ref().clone());
    }
    let mut bound = targets.initial;
    if targets.infer {
      inputs.extend(named.iter().map(|(_, value)| value));
      let mut partial = Substitution::new();
      for source in declaration_order(&slots, count) {
        let slot = slots.get(source).copied().unwrap_or(source);
        self.argument_evidence(
          &target.params[slot],
          inputs[source],
          locals,
          &mut bound,
          Some(&mut partial),
        );
      }
      // Preserve shapes such as page() -> [T] or keep([]) -> [T] for
      // related expressions. No missing slot can become an argument hint.
      self.remaining = self.remaining.checked_sub(target.slots)?;
      for slot in 0..target.slots {
        bound
          .entry(slot)
          .or_insert_with(|| partial.remove(&slot).unwrap_or(Ty::Never));
      }
    }
    substitute(&target.result, &bound, name.span).ok()?
  }

  fn argument_evidence(
    &mut self,
    formal: &Ty,
    arg: &Expr,
    locals: &Scope<'_>,
    bound: &mut Substitution,
    mut partial: Option<&mut Substitution>,
  ) -> Option<()> {
    // A method has already supplied the owner's parameters from its
    // receiver. Revisiting it at each step of a chain repeats the entire
    // preview of the preceding calls.
    fn unresolved(ty: &Ty, bound: &Substitution) -> bool {
      match ty {
        Ty::Param(i) => !bound.contains_key(i),
        _ => ty.parts().any(|t| unresolved(t, bound)),
      }
    }
    self.charge(formal)?;
    if !unresolved(formal, bound) {
      return None;
    }
    let (formal, actual) = match (formal, &arg.value) {
      (Ty::Function(inputs, ret), ExprKind::Lambda(..)) if inputs.len() <= 1 => {
        let param = match inputs.first() {
          None => None,
          Some(ty) => Some(
            substitute(ty, bound, arg.span)
              .ok()?
              .or_else(|| self.callback_parameter(arg, locals))?,
          ),
        };
        (
          ret.as_ref(),
          self.callback_result(arg, param.as_ref(), locals)?,
        )
      }
      _ => (formal, self.scoped_expr(arg, Some(locals))?),
    };
    let mut evidence = Substitution::new();
    if infer(formal, &actual, &mut evidence) {
      for (slot, ty) in evidence {
        if incomplete(&ty) {
          if let Some(sketch) = &mut partial {
            sketch.entry(slot).or_insert(ty);
          }
        } else if let Some(ty) = self.valid(ty) {
          bound.entry(slot).or_insert(ty);
        }
      }
    }
    Some(())
  }
}
