//! A callback can provide a result once all its inputs are known.
//! Read the types here. The ordinary call still resolves and checks each
//! reference and evaluates each argument exactly once.

use super::*;
use std::collections::VecDeque;

#[derive(Clone, Copy)]
pub(in crate::check) struct ContextualCall<'a> {
  pub span: Span,
  pub id: usize,
  pub params: &'a [Ty],
  pub omitted: &'a [usize],
}

impl ContextualCall<'_> {
  pub(super) fn has_callback(self, builder: &Builder<'_, '_>) -> bool {
    let sig = &builder.env.functions[self.id];
    self
      .omitted
      .iter()
      .any(|&i| matches!(sig.default_at(i), Some(ParameterDefault::Using(_))))
  }
}

#[derive(Clone, Copy)]
enum Callback<'a> {
  Omitted(&'a Ident),
  Written(&'a Expr),
}

fn missing_slot(ty: &Ty, bound: &Substitution) -> Option<usize> {
  if let Ty::Param(i) = ty {
    return (!bound.contains_key(i)).then_some(*i);
  }
  ty.parts().find_map(|part| missing_slot(part, bound))
}

impl Preview<'_, '_, '_> {
  pub(in crate::check) fn contextual_results(
    &mut self,
    call: ContextualCall<'_>,
    locals: &Scope<'_>,
    bound: &mut Substitution,
  ) {
    self.callback_results(call, locals, bound, &[]);
  }

  // A later written callback can be waiting for the same types as an
  // omitted one. Schedule both by the inputs they still require.
  pub(super) fn callback_results(
    &mut self,
    call: ContextualCall<'_>,
    locals: &Scope<'_>,
    bound: &mut Substitution,
    later: &[(&Ty, &Expr)],
  ) {
    let ContextualCall {
      span,
      id,
      params,
      omitted,
    } = call;
    let sig = &self.builder.env.functions[id];
    let mut ready = VecDeque::new();
    for &(ty, arg) in later {
      ready.push_back((ty, Callback::Written(arg)));
    }
    for &slot in omitted {
      if let Some(ParameterDefault::Using(name)) = sig.default_at(slot) {
        ready.push_back((&params[slot], Callback::Omitted(name)));
      }
    }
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
      let Some(actual) = self.callback_output(span, callback, inputs, bound, locals) else {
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

  fn callback_output(
    &mut self,
    span: Span,
    callback: Callback<'_>,
    formals: &[Ty],
    bound: &Substitution,
    locals: &Scope<'_>,
  ) -> Option<Ty> {
    let mut inputs = Vec::with_capacity(formals.len());
    for formal in formals {
      let ty = substitute(formal, bound, span).ok()??;
      self.charge(&ty)?;
      if incomplete(&ty) {
        return None;
      }
      inputs.push(ty);
    }
    let refs: Vec<_> = inputs.iter().collect();
    let name = match callback {
      Callback::Omitted(id) => &span.at(id.value.clone()),
      Callback::Written(expr) => {
        let result = self.callback_with_inputs(expr, &refs, locals)?;
        self.charge(&result)?;
        return usable_hint(&result).then_some(result);
      }
    };
    let ty = if let Some(receiver) = inputs.first()
      && let Some((_, Ty::Function(mut params, result))) =
        self.builder.required_method(receiver, name).ok()?
    {
      params.insert(0, receiver.clone());
      Ty::Function(params, result)
    } else if let Some(receiver) = inputs.first()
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
    (Ty::callback_inputs(&actual, &inputs) && usable_hint(&result)).then_some(*result)
  }
}
