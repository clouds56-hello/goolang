//! Resolve function names and the two independent groups of type
//! arguments on a qualified path. Aliases project a declaration's
//! signature into the caller's type parameters without copying its body.

use super::*;
use crate::resolve::{InterfaceBound, MemberAccess};
use std::borrow::Cow;

pub(in crate::check) struct Target<'a> {
  pub id: usize,
  pub params: Cow<'a, [Ty]>,
  pub result: Cow<'a, Ty>,
  pub bounds: Cow<'a, [InterfaceBound]>,
  pub slots: usize,
}

pub(in crate::check) struct Targets<'a> {
  pub choices: Vec<Target<'a>>,
  pub(super) tile_sizes: Box<[Option<u32>]>,
  pub initial: Substitution,
  pub owner: Option<Owner<'a>>,
  pub infer: bool,
  // The declaration index includes owner slots. Keep the source span
  // for each position explicitly requested by the caller.
  pub(super) placeholders: Vec<(usize, Span)>,
}

pub(in crate::check) struct Owner<'a> {
  name: Ident,
  template: Cow<'a, Ty>,
  slots: usize,
}

impl Owner<'_> {
  fn args(&self) -> &[Ty] {
    let (Ty::Struct(_, args) | Ty::Enum(_, args)) = self.template.as_ref() else {
      unreachable!()
    };
    args
  }

  pub(super) fn validate(&self, bindings: &Substitution) -> Result<()> {
    let span = self.name.span;
    let ty = substitute(&self.template, bindings, span)?.ok_or_else(|| {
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
    // Resolve the original declaration before specializing. Imports,
    // shadowing and receiver priority all apply to the unsuffixed name.
    if !args.is_empty()
      && let [id] = ids
      && let Some(kernel) = self.env.tiles.get(&self.env.functions[*id].name.value)
    {
      let mut targets = self.targets(name, &[], ids, None, Substitution::new())?;
      targets.tile_sizes = kernel.arguments(args)?;
      return Ok(targets);
    }
    if let Some(arg) = args.iter().find(|t| matches!(t.value, TypeKind::Const(_))) {
      return Err(
        arg
          .span
          .error("only tile kernels take constant size arguments"),
      );
    }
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
    if template.present_members().is_some() {
      return Ok(None);
    }
    let missing = || {
      let error = name.span.error(format!(
        "no associated function `{}` on `{}`",
        name.value, path.name.value
      ));
      self.env.suggest_module_function(error, &path.name, name)
    };
    let (Ty::Struct(key, _) | Ty::Enum(key, _)) = template else {
      return Err(missing());
    };
    let Some(ids) = self.env.associated(key, name, MemberAccess::Qualified)? else {
      // Only an enum can fall through to variant lookup.
      return if matches!(template, Ty::Enum(..)) {
        Ok(None)
      } else {
        Err(missing())
      };
    };
    let (template, slots) = self.env.expression_template(path, template)?;
    let initial = if path.args.is_empty() {
      Substitution::new()
    } else {
      self.type_arguments(&path.name, &path.args, slots)?
    };
    let owner = Owner {
      name: path.name.clone(),
      template,
      slots,
    };
    let mut targets = self.targets(name, types, ids, Some(owner), initial)?;
    if self.partial_types(&path.args) {
      targets.record_placeholders(&path.args, 0);
    }
    Ok(Some(targets))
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
    let owner = Owner {
      name: name.span.at(key.to_string()),
      template: Cow::Borrowed(template),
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

  pub(super) fn targets(
    &self,
    name: &Ident,
    types: &[Type],
    ids: &[usize],
    owner: Option<Owner<'p>>,
    mut initial: Substitution,
  ) -> Result<Targets<'p>> {
    let before = owner.as_ref().map_or(0, |o| o.args().len());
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
    let projection = owner.as_ref().filter(|o| {
      before != after
        || o
          .args()
          .iter()
          .enumerate()
          .any(|(i, ty)| *ty != Ty::Param(i))
    });
    let mut choices = Vec::new();
    for &id in ids {
      let member_slots = arity(id);
      if !types.is_empty() && types.len() != member_slots {
        continue;
      }
      let sig = &self.env.functions[id];
      let (params, result, bounds) = if let Some(owner) = projection {
        // Map the original block parameters through the alias, then
        // shift the function's own parameters past the alias slots.
        let bound = owner
          .args()
          .iter()
          .cloned()
          .chain((after..after + member_slots).map(Ty::Param))
          .enumerate()
          .collect();
        let signature = Ty::function(sig.params.clone(), sig.result.clone());
        let Some(Ty::Function(params, result)) = substitute(&signature, &bound, name.span)? else {
          return Err(name.span.error("unresolved associated function signature"));
        };
        let mut bounds = Vec::with_capacity(sig.bounds.len());
        for rule in &sig.bounds {
          let contract = substitute(&rule.contract, &bound, name.span)?
            .ok_or_else(|| name.span.error("unresolved associated function bound"))?;
          bounds.push(InterfaceBound {
            slot: after + (rule.slot - before),
            contract,
          });
        }
        (Cow::Owned(params), Cow::Owned(*result), Cow::Owned(bounds))
      } else {
        (
          Cow::Borrowed(sig.params.as_slice()),
          Cow::Borrowed(&sig.result),
          Cow::Borrowed(sig.bounds.as_slice()),
        )
      };
      choices.push(Target {
        id,
        params,
        result,
        bounds,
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
    if let [target] = choices.as_slice()
      && !initial.is_empty()
      && initial.len() < target.slots
    {
      self.infer_bounds(&target.bounds, &mut initial, name.span)?;
    }
    let infer = initial.is_empty() || choices.iter().any(|target| target.slots > initial.len());
    let mut targets = Targets {
      choices,
      tile_sizes: Box::default(),
      initial,
      owner,
      infer,
      placeholders: Vec::new(),
    };
    if self.partial_types(types) {
      targets.record_placeholders(types, after);
    }
    Ok(targets)
  }
}

impl Targets<'_> {
  // The callee stores evidence in declaration order. Undo the owner
  // projection used for inference, including fixed and reordered aliases.
  pub(super) fn declaration_types(&self, bound: &Substitution, span: Span) -> Result<Substitution> {
    let Some(owner) = &self.owner else {
      return Ok(bound.clone());
    };
    let mut types = Substitution::new();
    for (slot, ty) in owner.args().iter().enumerate() {
      let actual = substitute(ty, bound, span)?
        .ok_or_else(|| span.error("cannot infer the associated type arguments"))?;
      types.insert(slot, actual);
    }
    for (&slot, ty) in bound.range(owner.slots..) {
      types.insert(owner.args().len() + (slot - owner.slots), ty.clone());
    }
    Ok(types)
  }

  fn record_placeholders(&mut self, types: &[Type], offset: usize) {
    for (index, ty) in types.iter().enumerate() {
      if placeholder(ty) {
        self.placeholders.push((offset + index, ty.span));
      }
    }
  }

  pub(super) fn unresolved(&self, bound: &Substitution) -> Option<Span> {
    self
      .placeholders
      .iter()
      .filter_map(|(i, span)| (!bound.contains_key(i)).then_some(*span))
      .min_by_key(|at| at.start)
  }
}
