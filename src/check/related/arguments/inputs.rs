//! Fill a written callback's inputs from contextual operations at the
//! same call. Retain only the requested input types from this preview.

use super::*;

impl ArgumentHints<'_> {
  pub(super) fn callback_inputs(
    &self,
    preview: &mut Preview<'_, '_, '_>,
    source: usize,
    call: ContextualCall<'_>,
    bound: &mut Substitution,
  ) -> Option<()> {
    preview.remaining = preview.remaining.checked_sub(call.omitted.len())?;
    if !call.has_callback(preview.builder) {
      return None;
    }
    let locals = Scope::new();
    let arg = self.inputs[source];
    let Ty::Function(params, _) = &self.formal[source] else {
      return None;
    };
    // Read the independent function shape once. A block can return
    // a local whose own lambda has an annotation and determines which
    // overload of an omitted operation must be used.
    if !matches!(arg.value, ExprKind::Lambda(..)) {
      match preview.receiver_in(arg, Some(&locals)) {
        Some(Ty::Function(known, _))
          if known.len() == params.len() && known.iter().any(peers::missing) => {}
        Some(Ty::Never) => {}
        // Unknown results (for instance an overloaded factory) may
        // already have their own input types. Leave them to the checker.
        _ => return None,
      }
    }
    let mut needed = Substitution::new();
    for param in params {
      preview.charge(param)?;
      mark_unresolved(param, &mut needed);
    }
    needed.retain(|slot, _| !bound.contains_key(slot));
    if needed.is_empty() {
      return None;
    }

    let mut probe = self.probe_inputs(preview, source, bound, call, &mut needed)?;
    for slot in needed.keys() {
      if let Some(value) = probe.remove(slot)
        && usable_hint(&value)
      {
        bound.entry(*slot).or_insert(value);
      }
    }
    Some(())
  }

  fn probe_inputs(
    &self,
    preview: &mut Preview<'_, '_, '_>,
    source: usize,
    bound: &Substitution,
    call: ContextualCall<'_>,
    needed: &mut Substitution,
  ) -> Option<Substitution> {
    let locals = Scope::new();
    // A later written argument can supply the receiver of an omitted
    // operation. Keep its preview separate from actual input checking.
    for ty in bound.values() {
      preview.charge(ty)?;
    }
    let mut probe = bound.clone();
    let mut later = Vec::new();
    for next in source + 1..self.inputs.len() {
      if preview.remaining == 0 {
        return None;
      }
      let formal = &self.formal[next];
      preview.charge(formal)?;
      let arg = self.inputs[next];
      if peers::needs_inputs(formal, arg, &probe) {
        if peers::reference(arg) {
          // A fixed function reference can already supply its inputs.
          preview.argument_evidence(formal, arg, &locals, &mut probe, None, None);
        } else {
          preview.lambda_annotations(formal, arg, &mut probe)?;
        }
        later.push((formal, arg));
      } else {
        preview.argument_evidence(formal, arg, &locals, &mut probe, None, None);
      }
    }
    // Keep tentative values local to the preview. Importing them
    // here could change literal widths or overloads in later arguments.
    needed.retain(|slot, _| !probe.contains_key(slot));
    if needed.is_empty() {
      return None;
    }
    // One annotation can establish another input of this same lambda.
    preview.lambda_annotations(&self.formal[source], self.inputs[source], &mut probe)?;
    preview.resolve_callback_overloads = true;
    preview.callback_results(call, &locals, &mut probe, &later);
    Some(probe)
  }

  // Only after a lambda input fails, identify the operation that should
  // have supplied its type. Leave body and annotation errors untouched.
  pub(in crate::check) fn missing_callback(
    &self,
    builder: &Builder<'_, '_>,
    source: usize,
    at: Span,
    call: ContextualCall<'_>,
    bound: &Substitution,
  ) -> Option<(usize, Substitution)> {
    let ExprKind::Lambda(args, _) = &self.inputs[source].value else {
      return None;
    };
    let Ty::Function(params, _) = &self.formal[source] else {
      return None;
    };
    let index = args
      .iter()
      .position(|(pattern, ty)| pattern.span == at && ty.is_none())?;
    let param = params.get(index)?;
    let mut preview = Preview::new(builder);
    let mut missing = Substitution::new();
    mark_unresolved(param, &mut missing);
    let probe = self.probe_inputs(&mut preview, source, bound, call, &mut missing)?;
    let sig = &builder.env.functions[call.id];
    let &slot = call.omitted.iter().find(|&&slot| {
      matches!(sig.default_at(slot), Some(ParameterDefault::Using(_)))
        && matches!(&call.params[slot], Ty::Function(_, output)
          if peers::relevant(output, &|i| missing.contains_key(&i) && !probe.contains_key(&i)))
    })?;
    Some((slot, probe))
  }
}

impl Preview<'_, '_, '_> {
  // In (s: str, n) => ..., s can identify the operation that supplies n.
  pub(super) fn lambda_annotations(
    &mut self,
    formal: &Ty,
    arg: &Expr,
    bound: &mut Substitution,
  ) -> Option<()> {
    if let Ty::Function(params, _) = formal {
      for (index, param) in params.iter().enumerate() {
        if param.has_param()
          && let Some(ty) = self.parameter_annotation(arg, params.len(), index)
          && !incomplete(&ty)
        {
          self.charge(&ty)?;
          if !infer(param, &ty, bound) {
            return None;
          }
        }
      }
    }
    Some(())
  }
}
