//! A named function needs one callback signature. When a multi group
//! needs the actual inputs, use that signature for a dispatching closure.
//! A reference always includes the full arity, including defaults.

use super::targets::Target;
use super::*;
use crate::types::{covers, infer};

#[derive(Clone, Copy)]
pub(in crate::check) enum Reference {
  Function,
  BoundMethod,
}

pub(in crate::check) struct Resolved {
  pub id: usize,
  pub ty: Ty,
  pub bounds: Vec<bounds::Requirement>,
  pub types: Substitution,
}

struct Callback<'a> {
  inputs: Vec<&'a Ty>,
  result: Option<&'a Ty>,
}

impl<'a> Callback<'a> {
  fn new(hint: Hint<'a>) -> Option<Self> {
    let (inputs, result) = match hint {
      Hint::Callback(inputs, result) => (
        inputs
          .iter()
          .map(Option::as_ref)
          .collect::<Option<Vec<_>>>()?,
        result,
      ),
      _ => {
        let (args, ret) = context::unique(hint.known(), |ty| match ty {
          Ty::Function(args, ret) => Some((args, ret.as_ref())),
          _ => None,
        })?;
        (args.iter().collect(), Some(ret))
      }
    };
    Self::complete(inputs, result)
  }

  fn complete(inputs: Vec<&'a Ty>, result: Option<&'a Ty>) -> Option<Self> {
    if inputs.iter().any(|ty| related::incomplete(ty)) || result.is_some_and(related::incomplete) {
      return None;
    }
    Some(Self { inputs, result })
  }

  fn bindings(
    &self,
    target: &Target<'_>,
    captured: usize,
    initial: &Substitution,
  ) -> Option<Substitution> {
    let params = &target.params[captured..];
    if params.len() != self.inputs.len() {
      return None;
    }
    let mut bound = initial.clone();
    for (formal, actual) in params.iter().zip(&self.inputs) {
      if bound.len() == target.slots {
        break;
      }
      if *formal == Ty::PythonDynamic && **actual == Ty::PyObject {
        continue;
      }
      if !infer(formal, actual, &mut bound) {
        return None;
      }
    }
    if bound.len() < target.slots
      && let Some(ret) = self.result
      && !infer(&target.result, ret, &mut bound)
    {
      return None;
    }
    Some(bound)
  }

  // Recheck all positions after substitution. Explicit choices can
  // resolve an open union in an alias, changing its canonical members.
  // A pending declaration must reach call_evidence before its result
  // can be compared. The probe then resolves it and retries the caller.
  fn accepts(&self, ty: &Ty) -> bool {
    matches!(ty, Ty::Function(args, result)
      if Ty::callback_inputs(args, &self.inputs)
        && (**result == Ty::Never || self.result.is_none_or(|expected| expected == result.as_ref())))
  }

  fn describe(&self) -> String {
    let inputs = self
      .inputs
      .iter()
      .map(ToString::to_string)
      .collect::<Vec<_>>()
      .join(", ");
    let output = self
      .result
      .map_or_else(|| "_".to_owned(), ToString::to_string);
    format!("({inputs}) => {output}")
  }
}

fn more_specific(a: &Target<'_>, b: &Target<'_>) -> bool {
  covers(&b.params, &a.params) && !covers(&a.params, &b.params)
}

impl Builder<'_, '_> {
  pub(in crate::check) fn prelude_reference(
    &mut self,
    name: &Ident,
    target: PreludeTarget<'_>,
    hint: Hint<'_>,
  ) -> Result<Value> {
    let Some(callback) = Callback::new(hint) else {
      self.check_prelude_types(name, target)?;
      return Err(
        name
          .span
          .error(format!(
            "prelude function `{}` needs a callback type",
            target.label(name)
          ))
          .help("Give the reference a function type or wrap a call in a typed lambda."),
      );
    };
    let (adapter, names) = self
      .prelude_function(name, target, &callback.inputs, callback.result)
      .map_err(|mut error| {
        if error.span != name.span {
          return error;
        }
        error.message = format!(
          "cannot use `{}` as {} ({})",
          target.label(name),
          callback.describe(),
          error.message
        );
        error
      })?;
    let ty = Ty::function(adapter.params.clone(), adapter.result.clone());
    let index = self.generated.prelude_adapter(ty.clone(), adapter);
    let captures = self.capture_values(names, name.span)?;
    Ok(self.value(ty, Op::Closure(self.env.functions.len() + index, captures)))
  }
}

impl Targets<'_> {
  pub(in crate::check) fn value(
    &self,
    builder: &mut Builder<'_, '_>,
    name: &Ident,
    receiver: Option<Value>,
    hint: Hint<'_>,
  ) -> Result<Value> {
    if let Some(callback) = Callback::new(hint)
      && self.dynamic_reference(builder, &callback.inputs)
      && let Some(value) = builder.multi_callback(
        name,
        self,
        receiver.as_ref(),
        &callback.inputs,
        callback.result,
      )?
    {
      return Ok(value);
    }
    if let Some(receiver) = receiver {
      let choice = self.reference(builder, name, Reference::BoundMethod, hint)?;
      builder.resolved_method(receiver, choice, name.span)
    } else {
      let choice = self.reference(builder, name, Reference::Function, hint)?;
      if !self.tile_sizes.is_empty() {
        let id = builder.tile_specialization(choice.id, &self.tile_sizes, name.span)?;
        return Ok(builder.value(choice.ty, Op::Closure(id, vec![])));
      }
      builder.resolved_function(choice, name.span)
    }
  }

  pub(in crate::check) fn fixed(&self) -> bool {
    matches!(self.choices.as_slice(), [target] if target.slots == self.initial.len())
  }

  pub(in crate::check) fn reference(
    &self,
    builder: &Builder<'_, '_>,
    name: &Ident,
    kind: Reference,
    hint: Hint<'_>,
  ) -> Result<Resolved> {
    let captured = usize::from(matches!(kind, Reference::BoundMethod));
    if self.fixed() {
      let target = &self.choices[0];
      return self.signature(name, target, captured, &self.initial);
    }
    let callback = Callback::new(hint)
      .or_else(|| {
        // A partially specified reference with one declaration can also
        // use its fixed types to pick a unique function in a result union.
        let [target] = self.choices.as_slice() else {
          return None;
        };
        if self.placeholders.is_empty()
          || self.initial.is_empty()
          || !matches!(hint.known(), Some(Ty::Union(_)))
        {
          return None;
        }
        let template = Ty::function(
          target.params[captured..].to_vec(),
          target.result.as_ref().clone(),
        );
        let ty = context::unique(hint.known(), |t| {
          context::result_match(&template, t, Some(&self.initial)).map(|_| t)
        })?;
        Callback::new(Hint::Value(Some(ty)))
      })
      .ok_or_else(|| self.missing_context(name, kind))?;

    self.select_reference(builder, name, captured, callback)
  }

  pub(super) fn matches_reference(
    &self,
    builder: &Builder<'_, '_>,
    name: &Ident,
    hint: Hint<'_>,
  ) -> bool {
    Callback::new(hint)
      .is_some_and(|callback| self.select_reference(builder, name, 0, callback).is_ok())
  }

  pub(in crate::check) fn preview_reference(
    &self,
    builder: &Builder<'_, '_>,
    name: &Ident,
    kind: Reference,
    inputs: &[&Ty],
  ) -> Option<Ty> {
    let callback = Callback::complete(inputs.to_vec(), None)?;
    let captured = usize::from(matches!(kind, Reference::BoundMethod));
    if self.dynamic_reference(builder, inputs) {
      return self.preview_multi_callback(builder, name, captured, inputs);
    }
    Some(
      self
        .select_reference(builder, name, captured, callback)
        .ok()?
        .ty,
    )
  }

  fn select_reference(
    &self,
    builder: &Builder<'_, '_>,
    name: &Ident,
    captured: usize,
    callback: Callback<'_>,
  ) -> Result<Resolved> {
    // If a unique winner exists, it replaces any earlier choice and
    // cannot be replaced. Check it against every match in a second pass.
    // Keep at most one expanded function type, even for a large group.
    let mut matches = Vec::new();
    let mut best: Option<(&Target<'_>, Resolved)> = None;
    for target in &self.choices {
      let Some(mut bound) = callback.bindings(target, captured, &self.initial) else {
        continue;
      };
      if bound.len() < target.slots {
        builder.infer_bounds(&target.bounds, &mut bound, name.span)?;
      }
      if bound.len() != target.slots {
        if self.choices.len() == 1
          && let Some(at) = self.unresolved(&bound)
        {
          return Err(missing_type(at));
        }
        continue;
      }
      let choice = match self.signature(name, target, captured, &bound) {
        Ok(choice) if callback.accepts(&choice.ty) => choice,
        Err(e) if self.choices.len() == 1 => return Err(e),
        _ => continue,
      };
      matches.push(target);
      if best
        .as_ref()
        .is_none_or(|(other, _)| more_specific(target, other))
      {
        best = Some((target, choice));
      }
    }
    let Some((winner, choice)) = best else {
      return Err(
        name
          .span
          .error(format!(
            "no matching reference to `{}` for {}",
            name.value,
            callback.describe()
          ))
          .help("Check all parameters, including defaults, and supply any missing type arguments."),
      );
    };
    if matches
      .iter()
      .any(|other| other.id != winner.id && !more_specific(winner, other))
    {
      return Err(
        name
          .span
          .error(format!(
            "ambiguous reference to `{}` for {}",
            name.value,
            callback.describe()
          ))
          .help("Supply explicit type arguments or wrap a more specific call in a lambda."),
      );
    }
    Ok(choice)
  }

  fn missing_context(&self, name: &Ident, kind: Reference) -> Diagnostic {
    if self.choices.len() == 1
      && let Some(at) = self.unresolved(&self.initial)
    {
      return missing_type(at);
    }
    let error = |message| name.span.error(message);
    let label = &name.value;
    match kind {
      Reference::BoundMethod if self.choices.len() > 1 => {
        error(format!("ambiguous method reference `{label}`"))
          .help("Give the method a function type or use a direct call with arguments.")
      }
      Reference::BoundMethod => error(format!("method `{label}` needs type arguments as a value"))
        .help(format!(
          "Give it a function type or specify the arguments with `value.{label}::<Type>`."
        )),
      Reference::Function if self.choices.len() > 1 && !self.initial.is_empty() => {
        error(format!("ambiguous reference to `{label}`"))
          .help("Give the reference a function type or use a call with value arguments.")
      }
      Reference::Function => name
        .span
        .error("use a direct call for an overloaded or generic function")
        .help("Give the reference a function type or use `name::<Type>` to select a signature."),
    }
  }

  fn signature(
    &self,
    name: &Ident,
    target: &Target<'_>,
    captured: usize,
    bound: &Substitution,
  ) -> Result<Resolved> {
    let signature = Ty::function(
      target.params[captured..].to_vec(),
      target.result.as_ref().clone(),
    );
    let ty = substitute(&signature, bound, name.span)?.ok_or_else(|| {
      name
        .span
        .error("unresolved type arguments in function value")
    })?;
    ty.validate(false, name.span)?;
    if let Some(owner) = &self.owner {
      owner.validate(bound)?;
    }
    Ok(Resolved {
      id: target.id,
      ty,
      bounds: bounds::specialize(&target.bounds, bound, name.span)?,
      types: self.declaration_types(bound, name.span)?,
    })
  }
}
