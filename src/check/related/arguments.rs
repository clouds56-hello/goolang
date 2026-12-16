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

impl<'a> ArgumentHints<'a> {
  pub(in crate::check) fn new(
    inputs: &'a [&'a Expr],
    formal: &'a [Ty],
    slots: &'a [usize],
  ) -> Self {
    let mut sources = vec![0; inputs.len()];
    for (source, &slot) in slots.iter().enumerate() {
      sources[slot] = source;
    }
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
    if end <= self.next || self.remaining == 0 {
      return;
    }
    let mut preview = Preview::new(builder);
    preview.remaining = self.remaining;
    let scope = Scope::new();
    for &other in &self.sources[self.next..end] {
      if other <= source {
        continue;
      }
      preview.argument_evidence(&self.formal[other], self.inputs[other], &scope, bound);
    }
    self.next = end;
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
    let (name, types) = match &callee.value {
      E::Var(name) => (name, &[][..]),
      E::Specialize(base, types) => {
        let E::Var(name) = &base.value else {
          return None;
        };
        (name, types.as_slice())
      }
      _ => return None,
    };
    self.call(name, types, Some(arg), args, locals)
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
      E::Field(base, name) if prefix.is_none() => (name, Some(base.as_ref())),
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
    let env = self.builder.env;
    let ids = env.overloads(name)?;
    let count = usize::from(prefix.is_some()) + args.len() + named.len();
    self.remaining = self.remaining.checked_sub(count + ids.len())?;
    let mut inputs: Vec<_> = prefix.into_iter().chain(args).collect();
    let mut found = None;
    for &id in ids {
      let sig = &env.functions[id];
      if sig.params.len() != count || !types.is_empty() && sig.generics.len() != types.len() {
        continue;
      }
      if !named.is_empty() {
        self.remaining = self.remaining.checked_sub(count)?;
      }
      let Ok(slots) = sig.argument_slots(name, &inputs, named, name.span) else {
        continue;
      };
      if found.replace((sig, slots)).is_some() {
        // Never speculate about the winning overload from argument types.
        return None;
      }
    }
    let (sig, slots) = found?;
    if !sig.result.has_param() {
      return Some(sig.result.clone());
    }
    let bound = if types.is_empty() {
      inputs.extend(named.iter().map(|(_, value)| value));
      let ordered = if slots.is_empty() {
        inputs
      } else {
        let mut ordered = inputs.clone();
        for (source, slot) in slots.into_iter().enumerate() {
          ordered[slot] = inputs[source];
        }
        ordered
      };
      let mut bound = Substitution::new();
      for (formal, arg) in sig.params.iter().zip(ordered) {
        self.argument_evidence(formal, arg, locals, &mut bound);
      }
      bound
    } else {
      self
        .builder
        .type_arguments(name, types, sig.generics.len())
        .ok()?
    };
    substitute(&sig.result, &bound, name.span).ok()?
  }

  fn argument_evidence(
    &mut self,
    formal: &Ty,
    arg: &Expr,
    locals: &Scope<'_>,
    bound: &mut Substitution,
  ) -> Option<()> {
    self.charge(formal)?;
    if !formal.has_param() {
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
      _ => (formal, self.expr(arg, Some(locals))?),
    };
    let mut evidence = Substitution::new();
    if infer(formal, &actual, &mut evidence) {
      for (slot, ty) in evidence {
        if let Some(ty) = self.valid(ty) {
          bound.entry(slot).or_insert(ty);
        }
      }
    }
    Some(())
  }
}
