//! An omitted callback can provide a result once all of its inputs are
//! known. Probe the reference without emitting code or reading a value.
//! The ordinary call still resolves and checks every supplied reference.

use super::*;
use std::collections::VecDeque;

fn missing_slot(ty: &Ty, bound: &Substitution) -> Option<usize> {
  if let Ty::Param(i) = ty {
    return (!bound.contains_key(i)).then_some(*i);
  }
  ty.parts().find_map(|part| missing_slot(part, bound))
}

impl Preview<'_, '_, '_> {
  pub(in crate::check) fn contextual_results(
    &mut self,
    span: Span,
    id: usize,
    params: &[Ty],
    omitted: &[usize],
    locals: &Scope<'_>,
    bound: &mut Substitution,
  ) {
    let sig = &self.builder.env.functions[id];
    let mut ready = omitted
      .iter()
      .filter_map(|&slot| {
        let ParameterDefault::Using(name) = sig.default_at(slot)? else {
          return None;
        };
        Some((&params[slot], name))
      })
      .collect::<VecDeque<_>>();
    // Park each dependent callback until its first missing input becomes
    // available. An unseeded cycle simply leaves substitutions unresolved.
    let mut waiting = BTreeMap::<usize, Vec<_>>::new();
    while let Some((ty, callback)) = ready.pop_front() {
      let Ty::Function(inputs, result) = ty else {
        continue;
      };
      if missing_slot(result, bound).is_none() {
        continue;
      }
      if self.charge(ty).is_none() {
        break;
      }
      if let Some(slot) = inputs.iter().find_map(|t| missing_slot(t, bound)) {
        waiting.entry(slot).or_default().push((ty, callback));
        continue;
      }
      let name = span.at(callback.value.clone());
      let Some(actual) = self.contextual_result(&name, inputs, bound, locals) else {
        continue;
      };
      // A partially matching result must never leak early bindings into
      // later callbacks. Existing inputs and result context remain fixed.
      let mut inferred = Substitution::new();
      if !infer(result, &actual, &mut inferred)
        || inferred
          .iter()
          .any(|(slot, ty)| bound.get(slot).is_some_and(|known| known != ty))
      {
        continue;
      }
      for (slot, ty) in inferred {
        if let Some(tasks) = waiting.remove(&slot) {
          ready.extend(tasks);
        }
        bound.entry(slot).or_insert(ty);
      }
    }
  }

  fn contextual_result(
    &mut self,
    name: &Ident,
    formals: &[Ty],
    bound: &Substitution,
    locals: &Scope<'_>,
  ) -> Option<Ty> {
    let mut inputs = Vec::with_capacity(formals.len());
    for formal in formals {
      let ty = substitute(formal, bound, name.span).ok()??;
      self.charge(&ty)?;
      if incomplete(&ty) {
        return None;
      }
      inputs.push(ty);
    }
    let refs: Vec<_> = inputs.iter().collect();
    let ty = if let Some(receiver) = inputs.first()
      && let Some(methods) = self.builder.method_targets(receiver, name, &[]).ok()?
    {
      if !self.resolve_callback_overloads && methods.choices.len() > 1 {
        return None;
      }
      self.reference_value(name, methods, calls::Reference::Function, Some(&refs))?
    } else {
      if !self.resolve_callback_overloads
        && self
          .builder
          .env
          .overloads(name)
          .is_some_and(|ids| ids.len() > 1)
        && self.variable(name, locals).is_none()
      {
        return None;
      }
      let expr = name.span.at(ExprKind::Var(name.clone()));
      self.reference_expr(&expr, Some(locals), Some(&refs))?
    };
    let Ty::Function(actual, result) = ty else {
      return None;
    };
    self.charge(&result)?;
    (actual == inputs && usable_hint(&result)).then_some(*result)
  }
}
