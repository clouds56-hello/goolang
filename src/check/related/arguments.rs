//! A named call may mention a later declaration slot first. Keep that
//! rule's preview independent of the extra work for missing arguments.
//! Each pass shares its budget across the entire call.

use super::*;

mod inputs;

pub(in crate::check) struct ArgumentHints<'a> {
  inputs: &'a [&'a Expr],
  formal: &'a [Ty],
  slots: &'a [usize],
  sources: Vec<usize>,
  next: usize,
  remaining: usize,
  peer_budget: usize,
  callback_budget: usize,
  partial: Substitution,
}

// Gaps for omitted defaults have no entry in source order.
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
    let sources = if slots.is_empty() {
      vec![]
    } else {
      declaration_order(slots, inputs.len())
    };
    Self {
      inputs,
      formal,
      slots,
      sources,
      next: 0,
      remaining: EVIDENCE_LIMIT,
      peer_budget: EVIDENCE_LIMIT,
      callback_budget: EVIDENCE_LIMIT,
      partial: Substitution::new(),
    }
  }

  pub(in crate::check) fn before(
    &mut self,
    builder: &Builder<'_, '_>,
    source: usize,
    bound: &mut Substitution,
    call: ContextualCall<'_>,
  ) -> Option<Ty> {
    if !self.slots.is_empty() {
      self.declared_first(builder, source, bound);
    }
    let mut preview = Preview::new(builder);
    preview.remaining = self.peer_budget;
    let formal = &self.formal[source];
    let shape = if self.peer_budget > 0 && (source + 1 < self.inputs.len() || shared_tuple(formal))
    {
      preview.complete_argument(
        &self.inputs[source..],
        &self.formal[source..],
        bound,
        &self.partial,
      )
    } else {
      None
    };
    self.peer_budget = preview.remaining;
    if !call.omitted.is_empty()
      && self.callback_budget > 0
      && peers::needs_inputs(formal, self.inputs[source], bound)
    {
      // A speculative callback cannot spend the budget for later literals.
      preview.remaining = self.callback_budget;
      self.callback_inputs(&mut preview, source, call, bound);
      self.callback_budget = preview.remaining;
    }
    shape
  }

  fn declared_first(&mut self, builder: &Builder<'_, '_>, source: usize, bound: &mut Substitution) {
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
      preview.argument_evidence(
        &self.formal[other],
        self.inputs[other],
        &scope,
        bound,
        Some(&mut self.partial),
        None,
      );
    }
    self.remaining = preview.remaining;
  }
}

// An input we could not inspect only obscures parameters it supplies.
// In skip<T, U>(first: T, second: U) -> U, a call to an overload in
// first cannot remove the hint for a literal in second.
pub(super) fn mark_unresolved(ty: &Ty, partial: &mut Substitution) {
  if let Ty::Param(i) = ty {
    partial.insert(*i, UNRESOLVED);
  }
  for part in ty.parts() {
    mark_unresolved(part, partial);
  }
}

impl Preview<'_, '_, '_> {
  pub(super) fn target_result(
    &mut self,
    name: &Ident,
    targets: calls::Targets<'_>,
    args: calls::Arguments<'_, Ty>,
    locals: &Scope<'_>,
  ) -> Option<Ty> {
    let named = args.named;
    let count = usize::from(args.prefix.is_some()) + args.positional.len() + named.len();
    self.remaining = self.remaining.checked_sub(count + targets.choices.len())?;
    let mut inputs = args.positional_inputs();
    let mut first = args.first;
    let mut found = None;
    let mut ambiguous = false;
    let mut owners = Vec::new();
    let mut unbounded = false;
    for target in &targets.choices {
      let sig = &self.builder.env.functions[target.id];
      if !sig.accepts_count(count) {
        continue;
      }
      if !named.is_empty() || count < sig.params.len() {
        self.remaining = self.remaining.checked_sub(sig.params.len())?;
      }
      let Ok((slots, omitted)) = sig.argument_slots(name, &inputs, named, 0, name.span) else {
        continue;
      };
      if self.tracking_owners() && targets.choices.len() > 1 {
        match target.result.as_ref() {
          Ty::Param(_) | Ty::Interface(..) => unbounded = true,
          Ty::Struct(key, _) | Ty::Enum(key, _) => owners.push(key.clone()),
          _ => {}
        }
      }
      if found.replace((target, slots, omitted)).is_some() {
        // Never speculate about the winning overload from argument types.
        if !self.tracking_owners() {
          // With multiple layouts, direct() checks the arguments without
          // consulting the expected result. A generic wrapper may pass
          // that independent result straight to a sequence consumer.
          return self.mark_overloads.then_some(OVERLOADED);
        }
        if unbounded {
          return None;
        }
        ambiguous = true;
      }
    }
    if ambiguous {
      return self.overloaded(owners);
    }
    let (target, slots, omitted) = found?;
    if !target.result.has_param() {
      return Some(target.result.as_ref().clone());
    }
    let mut bound = targets.initial;
    let mut unresolved_input = false;
    if targets.infer {
      inputs.extend(named.iter().map(|(_, value)| value));
      let mut partial = Substitution::new();
      // A call used as evidence can itself take a callback before
      // the value giving its inputs. Only delay the read-only preview
      // of that callback. Preserve order within both groups.
      let mut early = Vec::new();
      let mut late = Vec::new();
      for source in declaration_order(&slots, count) {
        let slot = slots.get(source).copied().unwrap_or(source);
        let mut known = if source == 0 { first.take() } else { None };
        let mut delay = peers::needs_inputs(&target.params[slot], inputs[source], &bound);
        if delay && peers::reference(inputs[source]) {
          // A fixed reference can already supply its own types. Preserve
          // its position and reuse that evidence during inference.
          known = known
            .filter(|ty| *ty != UNRESOLVED)
            .or_else(|| self.receiver_in(inputs[source], Some(locals)));
          delay = known == Some(Ty::Never);
        }
        let group = if delay { &mut late } else { &mut early };
        group.push((source, known));
      }
      let context = ContextualCall {
        span: name.span,
        id: target.id,
        params: &target.params,
        omitted: &omitted,
      };
      let mut pending = Vec::new();
      if !late.is_empty() && context.has_callback(self.builder) {
        for &(source, _) in &late {
          let slot = slots.get(source).copied().unwrap_or(source);
          pending.push((&target.params[slot], inputs[source]));
        }
      }
      let prefix = early.len();
      for (index, (source, known)) in early.into_iter().chain(late).enumerate() {
        if index == prefix && !pending.is_empty() && bound.len() < target.slots {
          for &(formal, arg) in &pending {
            self.lambda_annotations(formal, arg, &mut bound)?;
          }
          self.callback_results(context, locals, &mut bound, &pending);
        }
        let slot = slots.get(source).copied().unwrap_or(source);
        if self
          .argument_evidence(
            &target.params[slot],
            inputs[source],
            locals,
            &mut bound,
            Some(&mut partial),
            known,
          )
          .is_none()
        {
          if self.checking_receiver {
            self.charge(&target.params[slot])?;
            mark_unresolved(&target.params[slot], &mut partial);
          } else {
            unresolved_input = true;
          }
        }
      }
      if !omitted.is_empty() && bound.len() < target.slots {
        self.contextual_results(context, locals, &mut bound);
      }
      if !target.bounds.is_empty() && bound.len() < target.slots {
        self.remaining = self.remaining.checked_sub(target.bounds.len())?;
        self
          .builder
          .infer_bounds(&target.bounds, &mut bound, name.span)
          .ok()?;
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
    let result = substitute(&target.result, &bound, name.span).ok()??;
    // An unconstrained result such as empty<T>() needs context. A hole
    // caused by an unexamined argument, as in id(overloaded(x)), can
    // instead hide a concrete receiver. Only the former is a useful hint.
    if unresolved_input && incomplete(&result) {
      return None;
    }
    Some(result)
  }

  fn argument_evidence(
    &mut self,
    formal: &Ty,
    arg: &Expr,
    locals: &Scope<'_>,
    bound: &mut Substitution,
    mut partial: Option<&mut Substitution>,
    known: Option<Ty>,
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
      return Some(());
    }
    use ExprKind as E;
    let actual = match (formal, &arg.value) {
      (Ty::Function(params, _), _) if peers::reference(arg) => {
        if let Some(ty) = known.filter(|ty| !hole(ty)) {
          ty
        } else {
          let mut size = TypeSize::default();
          let types = params
            .iter()
            .map(|param| {
              let ty = substitute(param, bound, arg.span).ok()??;
              size.include(&ty, arg.span).ok()?;
              Some(ty)
            })
            .collect::<Option<Vec<_>>>();
          let inputs = types.as_ref().map(|args| args.iter().collect::<Vec<_>>());
          let ty = self.reference_expr(arg, Some(locals), inputs.as_deref())?;
          self.charge(&ty)?;
          ty
        }
      }
      // A callback chosen inside a block, match or loop has the same
      // return type as the lambda which reaches this argument.
      (
        Ty::Function(params, _),
        E::Lambda(..) | E::Block(_) | E::Loop(..) | E::If(..) | E::Match(..),
      ) => {
        let mut types = Vec::with_capacity(params.len());
        let mut size = TypeSize::default();
        for (i, param) in params.iter().enumerate() {
          let mut ty = substitute(param, bound, arg.span)
            .ok()?
            .or_else(|| self.parameter_at(arg, locals, params.len(), i))?;
          if ty == Ty::Never
            && let Some(known) = partial.as_deref()
            && let Some(prior) = substitute(param, known, arg.span).ok()?
          {
            ty = prior;
          }
          size.include(&ty, arg.span).ok()?;
          types.push(ty);
        }
        let inputs = types.iter().collect::<Vec<_>>();
        let ret = self.callback_with_inputs(arg, &inputs, locals)?;
        size.include(&ret, arg.span).ok()?;
        Ty::function(types, ret)
      }
      // Remember an unsuccessful ordinary preview too. A receiver-only
      // result cannot supply a generic argument to the lexical function.
      _ if known == Some(UNRESOLVED) => return None,
      _ => known.or_else(|| self.expr(arg, Some(locals)))?,
    };
    let mut evidence = Substitution::new();
    let mut matched = infer(formal, &actual, &mut evidence);
    if !matched
      && let Ty::Interface(key, _) = formal
      && !incomplete(&actual)
    {
      self.remaining = self
        .remaining
        .checked_sub(self.builder.env.interfaces[key.as_str()].len())?;
      evidence.clear();
      self
        .builder
        .infer_interface(formal, &actual, &mut evidence, arg.span)
        .ok()?;
      matched = !evidence.is_empty();
    }
    if matched {
      for (slot, ty) in evidence {
        if incomplete(&ty) {
          if let Some(sketch) = &mut partial {
            sketch.entry(slot).or_insert(ty);
          }
        } else if let Some(ty) = self.valid(ty) {
          bound.entry(slot).or_insert(ty);
        }
      }
    } else if self.checking_receiver && obscured(&actual) {
      // Conflicting holes such as (T) => T against (x) => [] can
      // still use context. An opaque component requires a real lookup.
      return None;
    }
    Some(())
  }
}

// An independently matching argument keeps its existing widths. For
// example, 2147483647 + 1 + 0n already yields int. A new int hint would
// widen the first addition and change its value.
pub(in crate::check) struct SharedHints {
  remaining: usize,
}

impl Default for SharedHints {
  fn default() -> Self {
    Self {
      remaining: EVIDENCE_LIMIT,
    }
  }
}

impl SharedHints {
  pub(in crate::check) fn needs(
    &mut self,
    builder: &Builder<'_, '_>,
    arg: &Expr,
    expected: &Ty,
  ) -> bool {
    let mut preview = Preview::new(builder);
    preview.remaining = self.remaining;
    let result = preview.shared_input(arg, expected);
    self.remaining = preview.remaining;
    result.unwrap_or(false)
  }
}

impl Preview<'_, '_, '_> {
  // A generic consumer can know the return type before the inputs.
  // An annotated lambda may already produce that result independently.
  // Supplying it again would change widths in the body.
  pub(in crate::check) fn selected_callback(self, expr: &Expr, result: &Ty) -> bool {
    match self.receiver(expr) {
      Some(Ty::Never) => true,
      Some(Ty::Function(args, out)) => {
        args.iter().any(incomplete) || (*out != *result && Self::compatible(&out, result))
      }
      _ => false,
    }
  }

  pub(super) fn shared_input(&mut self, arg: &Expr, expected: &Ty) -> Option<bool> {
    let scope = Scope::new();
    let fits = |ty: &Ty| {
      ty == expected || matches!(expected, Ty::Union(ts) if crate::types::fits_union(ty, ts))
    };
    self.first_only = true;
    let actual = self.receiver_in(arg, Some(&scope))?;
    if fits(&actual) || !Self::compatible(&actual, expected) {
      return Some(false);
    }
    // Ordinary peer inference can fill a missing component after all.
    // Preserve that narrower result until the selected call widens it.
    if incomplete(&actual) {
      self.first_only = false;
      let merged = if Self::needs_callback(&actual, expected) {
        self.expr(arg, Some(&scope))
      } else {
        self.receiver_in(arg, Some(&scope))
      };
      if merged.as_ref().is_some_and(fits) {
        return Some(false);
      }
    }
    Some(self.remaining > 0)
  }

  // The ordinary peer pass can infer data in an annotated lambda's
  // body. It cannot infer an earlier lambda parameter from a later
  // lambda, or a missing function type from a later lambda's signature.
  fn needs_callback(actual: &Ty, expected: &Ty) -> bool {
    fn contains_callback(ty: &Ty) -> bool {
      matches!(ty, Ty::Function(..)) || ty.parts().any(contains_callback)
    }
    if actual == &Ty::Never {
      return contains_callback(expected);
    }
    if let Ty::Function(inputs, _) = actual
      && inputs.iter().any(incomplete)
    {
      return true;
    }
    if let Ty::Union(types) = expected {
      return types.iter().any(|ty| Self::needs_callback(actual, ty));
    }
    actual
      .parts()
      .zip(expected.parts())
      .any(|(a, b)| Self::needs_callback(a, b))
  }

  // The ordinary checker decides whether a default can change. A set
  // literal can take the frozen form, but a stored set keeps its kind.
  fn compatible(actual: &Ty, expected: &Ty) -> bool {
    match (actual, expected) {
      (Ty::Never, _) | (Ty::I32, Ty::Int) | (Ty::Bytes, Ty::ByteArray) => true,
      (Ty::Set(a, false), Ty::Set(b, true)) => Self::compatible(a, b),
      (Ty::Union(from), Ty::Union(to)) => from
        .iter()
        .all(|a| to.iter().any(|t| Self::compatible(a, t))),
      (_, Ty::Union(ts)) => actual == expected || ts.iter().any(|ty| Self::compatible(actual, ty)),
      _ => crate::types::match_parts(actual, expected, Self::compatible),
    }
  }
}
