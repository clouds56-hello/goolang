//! Match labels to declaration slots before type inference. The caller sees
//! actual and formal types in source order throughout overload resolution.

use super::*;
use crate::resolve::Signature;
use crate::types::{accepts, covers, infer};
use std::borrow::Cow;

struct Layout<'a> {
  id: usize,
  formal: Cow<'a, [Ty]>,
  // The empty vector represents the ordinary positional calling convention.
  slots: Vec<usize>,
}

impl Signature<'_> {
  // Source position -> parameter slot. Keep the caller's spelling of an
  // imported name in diagnostics, never its package-qualified internal key.
  pub(in crate::check) fn argument_slots(
    &self,
    callee: &Ident,
    prefix: &[&Expr],
    named: &[(Ident, Expr)],
    span: Span,
  ) -> Result<Vec<usize>> {
    let count = prefix.len() + named.len();
    if named.is_empty() || prefix.len() > self.params.len() {
      arity(span, count, self.params.len())?;
      return Ok(vec![]);
    }
    let mut names: BTreeMap<_, _> = self
      .bindings
      .iter()
      .enumerate()
      .map(|(i, name)| (name.value.as_str(), i))
      .collect();
    let mut slots: Vec<_> = (0..prefix.len()).collect();
    for (label, _) in named {
      let name = &label.value;
      let Some(slot) = names.remove(name.as_str()) else {
        return Err(
          label
            .span
            .error(format!("unknown argument `{name}` for `{}`", callee.value)),
        );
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
    if let Some(slot) = names.values().copied().filter(|&i| i >= prefix.len()).min() {
      return Err(span.error(format!(
        "missing argument `{}` for `{}`",
        self.bindings[slot].value, callee.value
      )));
    }
    Ok(if slots.is_sorted() { vec![] } else { slots })
  }
}

impl<'a> Layout<'a> {
  fn new(id: usize, sig: &'a Signature<'_>, slots: Vec<usize>) -> Self {
    let formal = if slots.is_empty() {
      Cow::Borrowed(sig.params.as_slice())
    } else {
      Cow::Owned(slots.iter().map(|&slot| sig.params[slot].clone()).collect())
    };
    Self { id, formal, slots }
  }

  fn slot(&self, source: usize) -> usize {
    self.slots.get(source).copied().unwrap_or(source)
  }
}

struct Candidate<'a> {
  layout: Layout<'a>,
  params: Vec<Ty>,
  result: Ty,
}

impl Candidate<'_> {
  fn better_than(&self, other: &Self) -> bool {
    let a = &self.layout.formal;
    let b = &other.layout.formal;
    covers(b, a) && !covers(a, b)
  }
}

impl Builder<'_, '_> {
  pub(super) fn direct(
    &mut self,
    name: &Ident,
    types: &[Type],
    args: &[Expr],
    named: &[(Ident, Expr)],
    prefix: Option<&Expr>,
    span: Span,
  ) -> Result<Value> {
    let (ids, specified) = self.function_targets(name, types)?;
    if !named.is_empty() {
      unique(named.iter().map(|(label, _)| label), "named argument")?;
      if let Some((label, _)) = named.iter().find(|(label, _)| label.value == "_") {
        return Err(label.span.error("a discarded parameter is positional only"));
      }
    }
    let mut inputs: Vec<_> = prefix.into_iter().chain(args).collect();
    let argc = inputs.len() + named.len();
    let mut candidates = Vec::new();
    for &id in &ids {
      let sig = &self.env.functions[id];
      if ids.len() > 1 && sig.params.len() != argc {
        continue;
      }
      match sig.argument_slots(name, &inputs, named, span) {
        Ok(slots) => candidates.push(Layout::new(id, sig, slots)),
        Err(err) if ids.len() == 1 => return Err(err),
        Err(_) => continue,
      }
    }
    if candidates.is_empty() {
      if let Some((label, _)) = named.first()
        && ids
          .iter()
          .any(|&id| self.env.functions[id].params.len() == argc)
      {
        return Err(label.span.error(format!(
          "no overload of `{}` accepts these argument names",
          name.value
        )));
      }
      return Err(span.error(format!(
        "no overload of `{}` takes {argc} arguments",
        name.value
      )));
    }
    inputs.extend(named.iter().map(|(_, value)| value));
    let hint = if let [layout] = candidates.as_slice() {
      Some(layout)
    } else {
      None
    };
    let values = self.arguments(&inputs, hint, &specified)?;
    let actual: Vec<_> = values.iter().map(|v| v.ty.clone()).collect();
    let mut viable = Vec::new();
    'candidate: for layout in candidates {
      let sig = &self.env.functions[layout.id];
      let mut bound = specified.clone();
      if specified.is_empty() {
        for (param, a) in layout.formal.iter().zip(&actual) {
          if a != &Ty::Never && !accepts(param, a, &mut bound) {
            continue 'candidate;
          }
        }
      }
      let Some(result) = substitute(&sig.result, &bound, span)? else {
        continue;
      };
      let mut params = vec![];
      for (p, a) in layout.formal.iter().zip(&actual) {
        let Some(ty) = substitute(p, &bound, span)? else {
          continue 'candidate;
        };
        // Explicit arguments may themselves refer to caller parameters.
        // Those are fixed types here, never variables of this overload.
        if !specified.is_empty()
          && *a != Ty::Never
          && ty != *a
          && !matches!(&ty, Ty::Union(ts) if crate::types::fits_union(a, ts))
        {
          continue 'candidate;
        }
        params.push(ty);
      }
      viable.push(Candidate {
        layout,
        params,
        result,
      });
    }
    let mut best = viable
      .iter()
      .filter(|c| !viable.iter().any(|other| other.better_than(c)));
    let Some(selected) = best.next() else {
      return Err(span.error(format!(
        "no matching overload of `{}` for ({})",
        name.value,
        format_types(&actual, ", ")
      )));
    };
    if best.next().is_some() {
      return Err(span.error(format!(
        "ambiguous call to `{}` for ({})",
        name.value,
        format_types(&actual, ", ")
      )));
    }
    let mut regs = vec![0; argc];
    for (index, (value, ty)) in values.into_iter().zip(&selected.params).enumerate() {
      regs[selected.layout.slot(index)] = self.coerce(value, Some(ty), span)?.reg;
    }
    Ok(self.value(selected.result.clone(), Op::Call(selected.layout.id, regs)))
  }

  fn arguments(
    &mut self,
    inputs: &[&Expr],
    hint: Option<&Layout<'_>>,
    specified: &Substitution,
  ) -> Result<Vec<Value>> {
    let mut bound = specified.clone();
    let infer_args = specified.is_empty();
    let mut pending = hint
      .filter(|layout| {
        infer_args && !layout.slots.is_empty() && layout.formal.iter().any(Ty::has_param)
      })
      .map(|layout| related::ArgumentHints::new(inputs, &layout.formal, &layout.slots));
    // Lower exactly once in source order. A guard that returns from the
    // caller can narrow names seen by subsequent arguments, never earlier ones.
    let mut values = Vec::with_capacity(inputs.len());
    for (source, arg) in inputs.iter().enumerate() {
      let formal = hint.map(|layout| &layout.formal[source]);
      if let Some(hints) = &mut pending
        && formal.is_some_and(Ty::has_param)
      {
        hints.before(self, source, &mut bound);
      }
      values.push(self.argument(arg, formal, &mut bound, infer_args)?);
    }
    Ok(values)
  }

  fn argument(
    &mut self,
    arg: &Expr,
    formal: Option<&Ty>,
    bound: &mut Substitution,
    infer_args: bool,
  ) -> Result<Value> {
    let ty = formal
      .map(|t| substitute(t, bound, arg.span))
      .transpose()?
      .flatten();
    // Earlier arguments can fix all lambda inputs before the callback's
    // result is known. Preserve that context and infer the result normally.
    let value = if ty.is_none()
      && let Some(Ty::Function(inputs, _)) = formal
      && let ExprKind::Lambda(params, body) = &arg.value
    {
      let inputs = inputs
        .iter()
        .map(|t| substitute(t, bound, arg.span))
        .collect::<Result<Option<Vec<_>>>>()?;
      self.lift(params, body, inputs.as_deref(), None, arg.span)?
    } else {
      self.expr(arg, ty.as_ref())?
    };
    if infer_args
      && value.ty != Ty::Never
      && let Some(t) = formal
    {
      infer(t, &value.ty, bound);
    }
    Ok(value)
  }
}
