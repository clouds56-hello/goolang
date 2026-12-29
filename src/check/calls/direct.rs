//! Match labels to declaration slots before type inference. The caller sees
//! actual and formal types in source order throughout overload resolution.

mod callback;
mod dispatch;
mod runtime;
mod specificity;

use super::*;
use crate::resolve::{Signature, unique};
use crate::types::infer;
use std::borrow::Cow;

struct Layout<'a> {
  id: usize,
  params: &'a [Ty],
  bounds: &'a [crate::resolve::InterfaceBound],
  result: &'a Ty,
  formal: Cow<'a, [Ty]>,
  // The empty vector represents the ordinary positional calling convention.
  slots: Vec<usize>,
  omitted: Vec<usize>,
}

impl Signature<'_> {
  // Source position -> parameter slot. Keep the caller's spelling of an
  // imported name in diagnostics, never its package-qualified internal key.
  pub(in crate::check) fn argument_slots(
    &self,
    callee: &Ident,
    prefix: &[&Expr],
    named: &[(Ident, Expr)],
    implicit: usize,
    span: Span,
  ) -> Result<(Vec<usize>, Vec<usize>)> {
    let count = prefix.len() + named.len();
    let total = self.params.len();
    if named.is_empty() || prefix.len() > total {
      if !self.accepts_count(count) {
        // Report only the arguments written inside a method call.
        let total = total - implicit;
        let count = count - implicit;
        if self.defaults.is_empty() {
          arity(span, count, total)?;
        }
        return Err(span.error(format!(
          "expected {} to {total} arguments, found {count}",
          self.required() - implicit
        )));
      }
      return Ok((vec![], (count..total).collect()));
    }
    let mut names: BTreeMap<_, _> = (0..total)
      .filter_map(|i| self.label(i).map(|name| (name.value.as_str(), i)))
      .collect();
    let mut slots: Vec<_> = (0..prefix.len()).collect();
    for (label, _) in named {
      let name = &label.value;
      let Some(slot) = names.remove(name.as_str()) else {
        let error = label
          .span
          .error(format!("unknown argument `{name}` for `{}`", callee.value));
        // A projected name belongs to the body. Point the caller at the
        // whole input when they try to use a component as a label.
        let Some(&(slot, _)) = self.bindings.iter().find(|(_, id)| id.value == *name) else {
          return Err(error);
        };
        return Err(error.help(match self.label(slot) {
          Some(outer) => format!("Pass the whole value using `{}:`.", outer.value),
          None => "Pass the whole value as a positional argument.".to_owned(),
        }));
      };
      if let Some(previous) = prefix.get(slot) {
        return Err(
          label
            .span
            .error(format!(
              "argument `{name}` was already supplied positionally"
            ))
            .previous(previous.span),
        );
      }
      slots.push(slot);
    }
    // Unlabeled patterns and repeated discards also occupy input slots.
    let mut supplied = vec![false; total];
    for &slot in &slots {
      supplied[slot] = true;
    }
    let omitted: Vec<_> = (prefix.len()..total).filter(|&i| !supplied[i]).collect();
    if let Some(&slot) = omitted.first()
      && slot < self.required()
    {
      return Err(span.error(format!(
        "missing {} for `{}`",
        self.argument_name(slot, implicit),
        callee.value
      )));
    }
    let identity = slots.iter().copied().eq(0..count);
    Ok((if identity { vec![] } else { slots }, omitted))
  }
}

impl<'a> Layout<'a> {
  fn new(target: &'a targets::Target<'_>, slots: Vec<usize>, omitted: Vec<usize>) -> Self {
    let params = target.params.as_ref();
    let formal = if slots.is_empty() {
      Cow::Borrowed(&params[..params.len() - omitted.len()])
    } else {
      Cow::Owned(slots.iter().map(|&slot| params[slot].clone()).collect())
    };
    Self {
      id: target.id,
      params,
      bounds: &target.bounds,
      result: &target.result,
      formal,
      slots,
      omitted,
    }
  }

  // A receiver or an explicit type argument can fix an input before a
  // multi call. Those types participate in ranking. Leave inferred slots
  // symbolic so repeated variables still constrain the whole signature.
  fn specialize(&mut self, initial: &Substitution, span: Span) -> Result<()> {
    if !initial.is_empty() {
      for i in 0..self.formal.len() {
        let ty = &self.formal[i];
        if ty.has_param()
          && let Some(fixed) = substitute(ty, initial, span)?
          && !fixed.has_param()
        {
          self.formal.to_mut()[i] = fixed;
        }
      }
    }
    Ok(())
  }

  // Each written argument has one entry in every compatible layout.
  // Resolve only bindings already known before argument inference. Slot
  // numbers of unbound parameters in different signatures are unrelated.
  fn fixed(&self, source: usize, initial: &Substitution, span: Span) -> Option<Cow<'_, Ty>> {
    let ty = &self.formal[source];
    if !ty.has_param() {
      return Some(Cow::Borrowed(ty));
    }
    let resolved = substitute(ty, initial, span).ok()??;
    related::usable_hint(&resolved).then_some(Cow::Owned(resolved))
  }

  fn shared<'s>(
    layouts: &'s [Self],
    source: usize,
    initial: &Substitution,
    span: Span,
  ) -> Option<Cow<'s, Ty>> {
    let mut types = layouts.iter().map(|l| l.fixed(source, initial, span));
    let first = types.next()??;
    types.all(|ty| ty.as_ref() == Some(&first)).then_some(first)
  }

  fn context(&self, span: Span) -> related::ContextualCall<'_> {
    related::ContextualCall {
      span,
      id: self.id,
      params: self.params,
      omitted: &self.omitted,
    }
  }

  fn slot(&self, source: usize) -> usize {
    self.slots.get(source).copied().unwrap_or(source)
  }
}

struct Candidate<'a> {
  layout: &'a Layout<'a>,
  params: Vec<Ty>,
  result: Ty,
  bound: Substitution,
  // Positions requiring a test on a live Python handle. Checking
  // applicability must never convert an operand or inspect its items.
  guards: Vec<usize>,
}

#[derive(Clone, Copy)]
struct Site<'a> {
  name: &'a Ident,
  targets: &'a Targets<'a>,
  inputs: &'a [&'a Expr],
  implicit: usize,
  span: Span,
}

impl Builder<'_, '_> {
  pub(super) fn direct<'e>(
    &mut self,
    name: &Ident,
    mut targets: Targets<'_>,
    args: Arguments<'e>,
    expected: Option<&Ty>,
    span: Span,
  ) -> Result<Value> {
    if let Some(arg) = args
      .positional
      .iter()
      .chain(args.named.iter().map(|(_, expr)| expr))
      .find(|expr| matches!(expr.value, ExprKind::Starred(_)))
    {
      return Err(
        arg
          .span
          .error("dynamic argument expansion requires a Python call"),
      );
    }
    let mut inputs = args.positional_inputs();
    let named = args.named;
    let choices = &targets.choices;
    if !named.is_empty() {
      unique(named.iter().map(|(label, _)| label), "named argument")?;
      if let Some((label, _)) = named.iter().find(|(label, _)| label.value == "_") {
        return Err(label.span.error("a discarded parameter is positional only"));
      }
    }
    let implicit = usize::from(args.prefix.is_some() && targets.owner.is_some());
    let argc = inputs.len() + named.len();
    let mut candidates = Vec::new();
    for target in choices {
      let sig = &self.env.functions[target.id];
      if choices.len() > 1 && !sig.accepts_count(argc) {
        continue;
      }
      match sig.argument_slots(name, &inputs, named, implicit, span) {
        Ok((slots, omitted)) => {
          let mut layout = Layout::new(target, slots, omitted);
          if sig.source.is_multi() {
            layout.specialize(&targets.initial, span)?;
          }
          candidates.push(layout);
        }
        Err(err) if choices.len() == 1 => return Err(err),
        Err(_) => continue,
      }
    }
    if candidates.is_empty() {
      if let Some((label, _)) = named.first()
        && choices
          .iter()
          .any(|target| self.env.functions[target.id].accepts_count(argc))
      {
        return Err(label.span.error(format!(
          "no overload of `{}` accepts these argument names",
          name.value
        )));
      }
      let argc = argc - implicit;
      return Err(span.error(format!(
        "no overload of `{}` takes {argc} arguments",
        name.value
      )));
    }
    inputs.extend(named.iter().map(|(_, value)| value));
    let values = if let [layout] = candidates.as_slice() {
      if targets.infer {
        let fixed = (!targets.placeholders.is_empty()).then_some(&targets.initial);
        for (slot, ty) in context::result_bindings(layout.result, expected, fixed) {
          // T? can be produced by T or by T? itself. Preserve an existing
          // nullable argument instead of forcing it into the present arm.
          if matches!(layout.result.present_members(), Some([Ty::Param(i)]) if *i == slot)
            && layout.formal.iter().zip(&inputs).any(|(formal, arg)| {
              if !formal.has_param() {
                return false;
              }
              let Some(actual) = related::Preview::new(self).receiver(arg) else {
                return false;
              };
              let mut evidence = Substitution::new();
              infer(formal, &actual, &mut evidence)
                && evidence
                  .get(&slot)
                  .is_some_and(|t| *t == Ty::NoneType || t.present_members().is_some())
            })
          {
            continue;
          }
          targets.initial.entry(slot).or_insert(ty);
        }
      }
      self.arguments(&inputs, args.first, layout, &targets, name.span)?
    } else {
      self.overloaded_arguments(&inputs, args.first, &candidates, &targets.initial)?
    };
    let site = Site {
      name,
      targets: &targets,
      inputs: &inputs,
      implicit,
      span,
    };
    self.dispatch_call(&site, &candidates, values)
  }

  // A layout describes the original argument order. Reuse it for every
  // combination of types without lowering the argument expressions again.
  fn applicable<'a>(
    &mut self,
    site: &Site<'_>,
    candidates: &'a [Layout<'a>],
    actual: &[Ty],
  ) -> Result<Vec<Candidate<'a>>> {
    let Site {
      name,
      targets,
      span,
      implicit,
      ..
    } = *site;
    let choices = &targets.choices;
    let infer_args = targets.infer;
    let mut viable = Vec::new();
    let unique_layout = candidates.len() == 1;
    'candidate: for layout in candidates {
      let sig = &self.env.functions[layout.id];
      let multi = sig.source.is_multi();
      let mut bound = targets.initial.clone();
      let mut guards = Vec::new();
      if infer_args {
        for (slot, (param, a)) in layout.formal.iter().zip(actual).enumerate() {
          if unique_layout && matches!(param, Ty::Interface(..)) && a != &Ty::Never {
            self.infer_interface(param, a, &mut bound, span)?;
            continue;
          }
          if a != &Ty::Never
            && !self
              .env
              .transparent
              .accepts_argument(param, a, &mut bound, span)?
          {
            if multi && runtime::testable(a, param) {
              guards.push(slot);
            } else if !self.shares_dictionary_as(a, param, span) {
              continue 'candidate;
            }
          }
        }
      }
      // An implicit callback cannot break a tie between overloads.
      if unique_layout && infer_args && !layout.omitted.is_empty() {
        related::Preview::for_call(self).contextual_results(
          layout.context(name.span),
          &related::Scope::new(),
          &mut bound,
        );
      }
      if infer_args {
        self.infer_bounds(layout.bounds, &mut bound, name.span)?;
      }
      // An explicit placeholder requests an inferred type even when a
      // declaration never mentions this parameter in its signature.
      if let Some(at) = targets.unresolved(&bound) {
        if unique_layout {
          for &slot in &layout.omitted {
            if let Some(ParameterDefault::Using(callback)) = sig.default_at(slot)
              && substitute(&layout.params[slot], &bound, span)?.is_none()
            {
              self.check_callback_inputs(callback, &layout.params[slot], &bound, name.span)?;
            }
          }
          return Err(missing_type(at));
        }
        continue 'candidate;
      }
      if let Some(owner) = &targets.owner
        && let Err(err) = owner.validate(&bound)
      {
        if choices.len() == 1 {
          return Err(err);
        }
        continue;
      }
      for &slot in &layout.omitted {
        let param = &layout.params[slot];
        if param.has_param() && substitute(param, &bound, span)?.is_none() {
          if choices.len() == 1 {
            if let Some(ParameterDefault::Using(callback)) = sig.default_at(slot) {
              self.check_callback_inputs(callback, param, &bound, name.span)?;
            }
            return Err(
              span
                .error(format!(
                  "cannot infer the type of omitted {} for `{}`",
                  sig.argument_name(slot, implicit),
                  name.value
                ))
                .help(
                  "Supply the argument, annotate the result or provide explicit type arguments.",
                ),
            );
          }
          continue 'candidate;
        }
      }
      let Some(result) = substitute(layout.result, &bound, span)? else {
        if choices.len() == 1 {
          return Err(
            span
              .error(format!(
                "cannot infer all type arguments of `{}`",
                name.value
              ))
              .help("Give the result a type annotation or supply type arguments with `::<...>`."),
          );
        }
        continue;
      };
      let mut params = vec![];
      for (p, a) in layout.formal.iter().zip(actual) {
        let Some(ty) = substitute(p, &bound, span)? else {
          if unique_layout && matches!(p, Ty::Interface(..)) {
            return Err(
              span
                .error(format!(
                  "cannot infer the interface arguments of `{}`",
                  name.value
                ))
                .help("Annotate the interface value or specify type arguments with `::<...>`."),
            );
          }
          continue 'candidate;
        };
        // Explicit arguments may themselves refer to caller parameters.
        // Those are fixed types here, never variables of this overload.
        if !infer_args
          && *a != Ty::Never
          && ty != *a
          && !a.widens_exception_to(&ty)
          && !a.widens_python_to(&ty)
          && !self.shares_dictionary_as(a, &ty, span)
          && !matches!(&ty, Ty::Union(ts) if crate::types::fits_union(a, ts))
          && self.env.transparent.injection(&ty, a, span)?.is_none()
        {
          if multi && runtime::testable(a, &ty) {
            guards.push(params.len());
          } else {
            continue 'candidate;
          }
        }
        params.push(ty);
      }
      viable.push(Candidate {
        layout,
        params,
        result,
        bound,
        guards,
      });
    }
    Ok(viable)
  }

  fn selected_call(
    &mut self,
    site: &Site<'_>,
    selected: &Candidate<'_>,
    values: &[Value],
    direct: bool,
  ) -> Result<Value> {
    let Site {
      name,
      targets,
      inputs,
      span,
      ..
    } = *site;
    let mut regs = vec![0; values.len() + selected.layout.omitted.len()];
    for (index, (value, ty)) in values.iter().cloned().zip(&selected.params).enumerate() {
      let argument = self.coerce(value, Some(ty), span)?;
      if direct
        && let Some(input) = inputs.get(index)
        && let Some(facts) = &mut self.generated.inspection
      {
        facts.coercion(input, &argument.ty, self.generics);
      }
      regs[selected.layout.slot(index)] = argument.reg;
    }
    let id = selected.layout.id;
    let requirements = bounds::specialize(selected.layout.bounds, &selected.bound, name.span)?;
    let mut tables = self.method_tables(&requirements, name.span)?;
    let types = targets.declaration_types(&selected.bound, name.span)?;
    self.call_evidence(id, &types, name.span, &mut tables)?;
    for &slot in &selected.layout.omitted {
      // Keep only the bindings during overload selection. Expand each
      // omitted callback separately after committing to the winner.
      let sig = &self.env.functions[id];
      regs[slot] = if let Some(ParameterDefault::Using(callback)) = sig.default_at(slot) {
        let ty = substitute(&selected.layout.params[slot], &selected.bound, span)?
          .expect("omitted types were checked during overload selection");
        self.using_argument(callback, &ty, name.span)?
      } else {
        self.default_value(id, slot, &regs, &tables)
      };
    }
    if direct && let Some(facts) = &mut self.generated.inspection {
      facts.target(span, id, &types, self.env, self.generics);
    }
    let id = self.bound_call(id, &mut regs);
    let id = self.tile_specialization(id, &targets.tile_sizes, name.span)?;
    let op = self.call_with_tables(id, &tables, regs);
    Ok(self.value(selected.result.clone(), op))
  }

  fn overloaded_arguments(
    &mut self,
    inputs: &[&Expr],
    mut first: Option<Value>,
    layouts: &[Layout<'_>],
    initial: &Substitution,
  ) -> Result<Vec<Value>> {
    let mut hints = related::SharedHints::default();
    let mut values = Vec::with_capacity(inputs.len());
    for (source, arg) in inputs.iter().enumerate() {
      let value = if let Some(value) = first.take() {
        value
      } else if let Some(ty) = Layout::shared(layouts, source, initial, arg.span)
        && let Some(expected) = context::literal(&arg.value, Some(&ty))
        && hints.needs(self, arg, expected)
      {
        // Keep the argument's own static type for overload selection.
        // Only the selected signature can inject a union in selected_call.
        self.lower_expr(arg, Hint::Value(Some(expected)), false)?
      } else {
        self.expr(arg, None)?
      };
      values.push(value);
    }
    Ok(values)
  }

  fn arguments(
    &mut self,
    inputs: &[&Expr],
    mut first: Option<Value>,
    layout: &Layout<'_>,
    targets: &Targets<'_>,
    span: Span,
  ) -> Result<Vec<Value>> {
    let infer_args = targets.infer;
    let mut bound = targets.initial.clone();
    let mut hints = related::SharedHints::default();
    let mut pending = (infer_args
      && (inputs.len() > 1
        || !layout.omitted.is_empty()
        || layout.formal.first().is_some_and(related::shared_tuple))
      && layout.formal.iter().any(Ty::has_param))
    .then(|| related::ArgumentHints::new(inputs, &layout.formal, &layout.slots));
    // Lower exactly once in source order. A guard that returns from the
    // caller can narrow names seen by subsequent arguments, never earlier ones.
    let mut values = Vec::with_capacity(inputs.len());
    for (source, arg) in inputs.iter().enumerate() {
      let formal = &layout.formal[source];
      // Argument names or count can leave just one overload. A dynamic
      // operand still requires the same applicability test, including
      // scalar decoding and subclass checks, as a larger group.
      if self.env.functions[layout.id].source.is_multi()
        && self.env.scopes.python_imports.is_some()
        && runtime::testable(&Ty::PyObject, formal)
      {
        values.push(match first.take() {
          Some(value) => value,
          None
            if let Some(expected) = context::literal(&arg.value, Some(formal))
              && hints.needs(self, arg, expected) =>
          {
            self.lower_expr(arg, Hint::Value(Some(expected)), false)?
          }
          None => self.expr(arg, None)?,
        });
        continue;
      }
      let shape = if let Some(hints) = &mut pending
        && first.is_none()
        && formal.has_param()
      {
        hints.before(self, source, &mut bound, layout.context(span))
      } else {
        None
      };
      let shape = shape.or_else(|| {
        if !targets.placeholders.is_empty() && first.is_none() {
          related::Preview::new(self).partial_argument(formal, arg, &bound)
        } else {
          None
        }
      });
      let value = self.argument(
        arg,
        formal,
        &mut bound,
        infer_args,
        first.take(),
        shape.as_ref(),
      );
      if let Err(error) = &value
        && !layout.omitted.is_empty()
        && let Some(hints) = &pending
        && let Some((slot, probe)) =
          hints.missing_callback(self, source, error.span, layout.context(span), &bound)
        && let Some(ParameterDefault::Using(callback)) =
          self.env.functions[layout.id].default_at(slot)
      {
        self.check_callback_inputs(callback, &layout.params[slot], &probe, span)?;
      }
      values.push(value?);
      if infer_args && !layout.bounds.is_empty() && bound.len() < targets.choices[0].slots {
        self.infer_bounds(layout.bounds, &mut bound, arg.span)?;
      }
    }
    Ok(values)
  }

  fn argument(
    &mut self,
    arg: &Expr,
    formal: &Ty,
    bound: &mut Substitution,
    infer_args: bool,
    evaluated: Option<Value>,
    shape: Option<&Ty>,
  ) -> Result<Value> {
    let ty = substitute(formal, bound, arg.span)?;
    // Substitute each position independently. One unknown parameter or
    // result must not discard information about the rest of the signature.
    // Looking for a method can evaluate an argument before choosing
    // a free function. Coerce it and use the same inference below.
    let value = if let Some(value) = evaluated {
      self.coerce(value, ty.as_ref(), arg.span)?
    } else if ty.is_none()
      && let Some(shape) = shape
    {
      self.expr_at(arg, Hint::data(shape), false)?
    } else if ty.is_none()
      && let Ty::Function(inputs, result) = formal
    {
      let mut inputs = inputs
        .iter()
        .map(|t| substitute(t, bound, arg.span))
        .collect::<Result<Vec<_>>>()?;
      self.complete_callback_inputs(arg, &mut inputs);
      let result = substitute(result, bound, arg.span)?;
      self.expr_at(arg, Hint::Callback(&inputs, result.as_ref()), false)?
    } else {
      self.expr(arg, ty.as_ref())?
    };
    if infer_args && value.ty != Ty::Never {
      if matches!(formal, Ty::Interface(..)) {
        self.infer_interface(formal, &value.ty, bound, arg.span)?;
      } else {
        self
          .env
          .transparent
          .accepts_argument(formal, &value.ty, bound, arg.span)?;
      }
    }
    Ok(value)
  }
}
