//! Complete missing positions in a single declared signature. Collect
//! evidence only for this argument so later concrete types cannot change
//! the defaults of intervening literals.

use super::*;
use std::collections::BTreeSet;

pub(in crate::check) fn missing(ty: &Ty) -> bool {
  *ty == Ty::Never || ty.parts().any(missing)
}

pub(super) fn relevant(ty: &Ty, test: &impl Fn(usize) -> bool) -> bool {
  match ty {
    Ty::Param(slot) => test(*slot),
    _ => ty.parts().any(|part| relevant(part, test)),
  }
}

// A tuple can carry repeated parameters even in a call with a
// single supplied value. A bare parameter never needs that preview.
pub(in crate::check) fn shared_tuple(ty: &Ty) -> bool {
  matches!(ty, Ty::Tuple(fields) if fields.iter().filter(|t| t.has_param()).take(2).count() == 2)
}

pub(super) fn reference(arg: &Expr) -> bool {
  use ExprKind as E;
  matches!(
    arg.value,
    E::Var(_) | E::Variant(..) | E::Field(..) | E::Specialize(..)
  )
}

pub(super) fn needs_inputs(formal: &Ty, arg: &Expr, bound: &Substitution) -> bool {
  use ExprKind as E;
  let Ty::Function(params, _) = formal else {
    return false;
  };
  params.iter().enumerate().any(|(i, param)| {
    relevant(param, &|slot| !bound.contains_key(&slot))
      && match &arg.value {
        E::Lambda(args, _) => args.get(i).is_some_and(|(_, ty)| ty.is_none()),
        E::Block(_) | E::If(..) | E::Match(..) | E::Loop(..) => true,
        _ => reference(arg),
      }
  })
}

// A missing value can stand for a whole type such as [T]. Follow the
// template down to T. Repeated parameters can fill each other's holes,
// and concrete fields are left to ordinary checking.
#[derive(Default)]
struct Sketch {
  values: Substitution,
  needed: BTreeSet<usize>,
}

impl Sketch {
  fn add(&mut self, slot: usize, ty: &Ty) -> bool {
    if missing(ty) {
      self.needed.insert(slot);
    }
    let value = self.values.entry(slot).or_insert(Ty::Never);
    if opaque(ty) && usable_hint(value) {
      return true;
    }
    fill(value, ty.clone(), Evidence::PreferLeft).is_some()
  }

  fn collect(&mut self, formal: &Ty, actual: &Ty) -> bool {
    if let Ty::Param(slot) = formal {
      return self.add(*slot, actual);
    }
    if !formal.has_param() {
      return true;
    }
    if hole(actual) {
      return formal.parts().all(|part| self.collect(part, actual));
    }
    if matches!(formal, Ty::Union(_)) {
      let mut matched = Substitution::new();
      return infer(formal, actual, &mut matched) && matched.iter().all(|(&i, ty)| self.add(i, ty));
    }
    crate::types::match_parts(formal, actual, |f, a| self.collect(f, a))
  }
}

impl Preview<'_, '_, '_> {
  // A fixed position can be nested inside the same argument as an
  // open one, e.g. `f::<int, _>((1, "x"))`. Preview the open fields,
  // then restore all fixed positions before lowering the expression.
  pub(in crate::check) fn partial_argument(
    &mut self,
    formal: &Ty,
    arg: &Expr,
    bound: &Substitution,
  ) -> Option<Ty> {
    if bound.is_empty()
      || matches!(formal, Ty::Param(_) | Ty::Function(..))
      || !relevant(formal, &|i| bound.contains_key(&i))
      || !relevant(formal, &|i| !bound.contains_key(&i))
    {
      return None;
    }
    self.charge(formal)?;
    let scope = Scope::new();
    let mut sketch = self.argument_shape(formal, arg, bound, &Substitution::new(), &scope)?;
    for (index, ty) in &mut sketch.values {
      if let Some(known) = bound.get(index) {
        self.charge(known)?;
        *ty = known.clone();
      }
    }
    substitute(formal, &sketch.values, arg.span).ok()?
  }

  pub(super) fn complete_argument(
    &mut self,
    inputs: &[&Expr],
    formal: &[Ty],
    bound: &mut Substitution,
    earlier: &Substitution,
  ) -> Option<Ty> {
    self.charge(&formal[0])?;
    if !relevant(&formal[0], &|slot| !bound.contains_key(&slot)) {
      return None;
    }
    let scope = Scope::new();
    let Sketch {
      mut values,
      mut needed,
    } = self.argument_shape(&formal[0], inputs[0], bound, &Substitution::new(), &scope)?;
    needed.retain(|slot| !bound.contains_key(slot));
    for (&slot, ty) in &mut values {
      if let Some(known) = bound.get(&slot) {
        self.charge(known)?;
        *ty = known.clone();
        continue;
      }
      if let Some(first) = earlier.get(&slot)
        && *first != Ty::Never
        && missing(first)
      {
        // An earlier declaration with incomplete fields used to take
        // its context from the first written value. Keep that value's
        // widths when they already suffice for both sides.
        self.charge(first)?;
        self.charge(ty)?;
        let mut merged = first.clone();
        if fill(&mut merged, ty.clone(), Evidence::LiteralDefaults).is_some() && merged != *ty {
          *ty = merged;
          needed.insert(slot);
        }
      }
    }
    let count = needed.len();
    if count == 0 {
      return None;
    }
    needed.retain(|slot| missing(&values[slot]));
    let mut extra = Substitution::new();
    for (param, arg) in formal[1..].iter().zip(&inputs[1..]) {
      if needed.is_empty() {
        break;
      }
      self.charge(param)?;
      if !relevant(param, &|slot| needed.contains(&slot)) {
        continue;
      }
      // In read(None, n => n + 1, 4), the callback supplies the
      // missing payload only after its own input is known. Do not bind
      // that input in the real call until we actually check it.
      if let Ty::Function(params, result) = param
        && relevant(result, &|slot| needed.contains(&slot))
        && needs_inputs(param, arg, bound)
      {
        self.callback_sources(
          params,
          &inputs[1..],
          &formal[1..],
          &scope,
          bound,
          &mut extra,
        )?;
      }
      let Some(evidence) = self.argument_shape(param, arg, bound, &extra, &scope) else {
        continue;
      };
      for (slot, ty) in evidence.values {
        if needed.contains(&slot) && !opaque(&ty) {
          let prior = values.get_mut(&slot)?;
          self.charge(prior)?;
          fill(prior, ty, Evidence::PreferLeft)?;
          if !missing(prior) {
            needed.remove(&slot);
          }
        }
      }
    }
    if needed.len() == count {
      return None;
    }
    // A tuple such as ([], overloaded(1)) still has a usable first
    // field. Only pass the partial shape to structured literals.
    let shape = if values.values().any(incomplete) {
      substitute(&formal[0], &values, inputs[0].span)
        .ok()
        .flatten()
        .filter(|t| matches!(t, Ty::Tuple(_) | Ty::List(_)) && incomplete(t))
    } else {
      None
    };
    for (slot, ty) in values {
      if usable_hint(&ty) {
        bound.entry(slot).or_insert(ty);
      }
    }
    shape
  }

  fn callback_sources(
    &mut self,
    params: &[Ty],
    inputs: &[&Expr],
    formal: &[Ty],
    scope: &Scope<'_>,
    bound: &Substitution,
    extra: &mut Substitution,
  ) -> Option<()> {
    let mut missing = Substitution::new();
    for param in params {
      arguments::mark_unresolved(param, &mut missing);
    }
    for &slot in missing.keys() {
      if let Some(known) = bound.get(&slot) {
        self.charge(known)?;
        extra.entry(slot).or_insert_with(|| known.clone());
      }
    }
    missing.retain(|slot, _| !extra.contains_key(slot));
    for (param, arg) in formal.iter().zip(inputs) {
      if missing.is_empty() {
        break;
      }
      self.charge(param)?;
      if !relevant(param, &|slot| missing.contains_key(&slot))
        || (!reference(arg) && needs_inputs(param, arg, bound))
      {
        continue;
      }
      if let Some(sketch) = self.argument_shape(param, arg, bound, extra, scope) {
        for (slot, ty) in sketch.values {
          if usable_hint(&ty) && missing.remove(&slot).is_some() {
            extra.insert(slot, ty);
          }
        }
      }
    }
    Some(())
  }

  fn argument_shape(
    &mut self,
    formal: &Ty,
    arg: &Expr,
    bound: &Substitution,
    extra: &Substitution,
    scope: &Scope<'_>,
  ) -> Option<Sketch> {
    let mut actual = self.receiver_in(arg, Some(scope))?;
    // The declaration supplies the arity even when a named callback
    // has several signatures. Fill the inputs before asking for a result.
    if actual == Ty::Never
      && let Ty::Function(params, _) = formal
    {
      self.remaining = self.remaining.checked_sub(params.len())?;
      actual = Ty::function(vec![Ty::Never; params.len()], Ty::Never);
    }
    if let Ty::Function(inputs, result) = &mut actual {
      // A lambda can expose its annotations even if its body contains
      // an overload. Never use the body to guess a missing input.
      let arity = inputs.len();
      for (index, ty) in inputs.iter_mut().enumerate() {
        if *ty != Ty::Never {
          continue;
        }
        if let Ty::Function(params, _) = formal
          && let Some(param) = params.get(index)
          && let Some(known) = substitute(param, bound, arg.span)
            .ok()?
            .or_else(|| substitute(param, extra, arg.span).ok().flatten())
        {
          *ty = known;
        } else if let Some(annotation) = self.parameter_at(arg, scope, arity, index) {
          *ty = annotation;
        }
        self.charge(ty)?;
      }
      if **result == Ty::Never && !inputs.iter().any(incomplete) {
        let args = inputs.iter().collect::<Vec<_>>();
        **result = self
          .callback_with_inputs(arg, &args, scope)
          .unwrap_or(UNRESOLVED);
      }
    }
    let mut sketch = Sketch::default();
    sketch.collect(formal, &actual).then_some(sketch)
  }
}
