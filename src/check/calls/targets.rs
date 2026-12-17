//! Resolve function names and the two independent groups of type
//! arguments on a qualified path. Aliases project a declaration's
//! signature into the caller's type parameters without copying its body.

use super::*;
use crate::resolve::MemberAccess;
use std::borrow::Cow;

pub(in crate::check) struct Target<'a> {
  pub id: usize,
  pub params: Cow<'a, [Ty]>,
  pub result: Cow<'a, Ty>,
  pub slots: usize,
}

pub(in crate::check) struct Targets<'a> {
  pub choices: Vec<Target<'a>>,
  pub initial: Substitution,
  pub owner: Option<Owner<'a>>,
  pub infer: bool,
}

impl Targets<'_> {
  pub(in crate::check) fn as_function(&self, name: &Ident) -> Result<(usize, Ty)> {
    let target = &self.choices[0];
    if target.slots != self.initial.len() || (self.choices.len() != 1 && self.initial.is_empty()) {
      return Err(
        name
          .span
          .error("use a direct call for an overloaded or generic function")
          .help("Use `name::<Type>` to select one generic function as a value."),
      );
    }
    if self.choices.len() != 1 {
      return Err(
        name
          .span
          .error(format!("ambiguous reference to `{}`", name.value))
          .help("Use a call with value arguments to select the overload."),
      );
    }
    self.function_signature(name, 0)
  }

  pub(in crate::check) fn as_bound_method(&self, name: &Ident) -> Result<(usize, Ty)> {
    let [target] = self.choices.as_slice() else {
      return Err(
        name
          .span
          .error(format!("ambiguous method reference `{}`", name.value))
          .help("Use a direct call with arguments to select the overload."),
      );
    };
    if target.slots != self.initial.len() {
      return Err(
        name
          .span
          .error(format!(
            "method `{}` needs type arguments as a value",
            name.value
          ))
          .help(format!(
            "Specify the method arguments with `value.{}::<Type>`.",
            name.value
          )),
      );
    }
    self.function_signature(name, 1)
  }

  fn function_signature(&self, name: &Ident, captured: usize) -> Result<(usize, Ty)> {
    let target = &self.choices[0];
    let signature = Ty::function(
      target.params[captured..].to_vec(),
      target.result.as_ref().clone(),
    );
    let ty = substitute(&signature, &self.initial, name.span)?.ok_or_else(|| {
      name
        .span
        .error("unresolved type arguments in function value")
    })?;
    ty.validate(false, name.span)?;
    if let Some(owner) = &self.owner {
      owner.validate(&self.initial)?;
    }
    Ok((target.id, ty))
  }
}

pub(in crate::check) struct Owner<'a> {
  name: Ident,
  template: &'a Ty,
  args: &'a [Ty],
  slots: usize,
}

impl Owner<'_> {
  pub(super) fn validate(&self, bindings: &Substitution) -> Result<()> {
    let span = self.name.span;
    let ty = substitute(self.template, bindings, span)?.ok_or_else(|| {
      span
        .error(format!(
          "cannot infer all type arguments of `{}`",
          self.name.value
        ))
        .help("Specify the type arguments on the owner, as in `Name::<Type>::function(...)`.")
    })?;
    ty.validate(false, span)
  }
}

impl<'p> Builder<'p, '_> {
  pub(in crate::check) fn function_targets(
    &self,
    name: &Ident,
    args: &[Type],
  ) -> Result<Targets<'p>> {
    let ids = self
      .env
      .overloads(name)
      .ok_or_else(|| self.env.unknown_function(name))?;
    self.targets(name, args, ids, None, Substitution::new())
  }

  pub(in crate::check) fn associated_targets(
    &self,
    path: &TypePath,
    name: &Ident,
    types: &[Type],
  ) -> Result<Option<Targets<'p>>> {
    let Some(template) = self.env.lookup_type(&path.name) else {
      return Err(self.env.unknown_member(&path.name, name));
    };
    let (Ty::Struct(key, args) | Ty::Enum(key, args)) = template else {
      return Ok(None);
    };
    let Some(ids) = self.env.associated(key, name, MemberAccess::Qualified)? else {
      if matches!(template, Ty::Struct(..)) {
        let error = name.span.error(format!(
          "no associated function `{}` on `{}`",
          name.value, path.name.value
        ));
        return Err(self.env.suggest_module_function(error, &path.name, name));
      }
      return Ok(None);
    };
    let slots = self.env.type_slots(&path.name);
    let initial = if path.args.is_empty() {
      Substitution::new()
    } else {
      self.type_arguments(&path.name, &path.args, slots)?
    };
    let owner = Owner {
      name: path.name.clone(),
      template,
      args,
      slots,
    };
    self
      .targets(name, types, ids, Some(owner), initial)
      .map(Some)
  }

  pub(in crate::check) fn method_targets(
    &self,
    receiver: &Ty,
    name: &Ident,
    types: &[Type],
  ) -> Result<Option<Targets<'p>>> {
    let (Ty::Struct(key, args) | Ty::Enum(key, args)) = receiver else {
      return Ok(None);
    };
    let Some(ids) = self.env.associated(key, name, MemberAccess::Method)? else {
      return Ok(None);
    };
    // A preview can identify the nominal owner before all of its
    // arguments are available. Only complete positions bind here.
    let template = &self.env.types[key.as_str()];
    let (Ty::Struct(_, parameters) | Ty::Enum(_, parameters)) = template else {
      unreachable!()
    };
    let owner = Owner {
      name: name.span.at(key.to_string()),
      template,
      args: parameters,
      slots: args.len(),
    };
    let initial = args
      .iter()
      .enumerate()
      .filter(|(_, t)| !related::incomplete(t))
      .map(|(i, t)| (i, t.clone()))
      .collect();
    self
      .targets(name, types, ids, Some(owner), initial)
      .map(Some)
  }

  fn targets(
    &self,
    name: &Ident,
    types: &[Type],
    ids: &[usize],
    owner: Option<Owner<'p>>,
    mut initial: Substitution,
  ) -> Result<Targets<'p>> {
    let before = owner.as_ref().map_or(0, |o| o.args.len());
    let after = owner.as_ref().map_or(0, |o| o.slots);
    let arity = |id: usize| self.env.functions[id].generics.len() - before;
    if !types.is_empty() {
      let slots = if let [id] = ids {
        arity(*id)
      } else {
        types.len()
      };
      let explicit = self.type_arguments(name, types, slots)?;
      initial.extend(explicit.into_iter().map(|(i, ty)| (after + i, ty)));
    }
    let projection = owner
      .as_ref()
      .filter(|o| before != after || o.args.iter().enumerate().any(|(i, ty)| *ty != Ty::Param(i)));
    let mut choices = Vec::new();
    for &id in ids {
      let member_slots = arity(id);
      if !types.is_empty() && types.len() != member_slots {
        continue;
      }
      let sig = &self.env.functions[id];
      let (params, result) = if let Some(owner) = projection {
        // Map the original block parameters through the alias, then
        // shift the function's own parameters past the alias slots.
        let bound = owner
          .args
          .iter()
          .cloned()
          .chain((after..after + member_slots).map(Ty::Param))
          .enumerate()
          .collect();
        let signature = Ty::function(sig.params.clone(), sig.result.clone());
        let Some(Ty::Function(params, result)) = substitute(&signature, &bound, name.span)? else {
          return Err(name.span.error("unresolved associated function signature"));
        };
        (Cow::Owned(params), Cow::Owned(*result))
      } else {
        (
          Cow::Borrowed(sig.params.as_slice()),
          Cow::Borrowed(&sig.result),
        )
      };
      choices.push(Target {
        id,
        params,
        result,
        slots: after + member_slots,
      });
    }
    if choices.is_empty() {
      let noun = if types.len() == 1 {
        "argument"
      } else {
        "arguments"
      };
      return Err(name.span.error(format!(
        "no overload of `{}` takes {} type {noun}",
        name.value,
        types.len()
      )));
    }
    let infer = initial.is_empty() || choices.iter().any(|target| target.slots > initial.len());
    Ok(Targets {
      choices,
      initial,
      owner,
      infer,
    })
  }
}
