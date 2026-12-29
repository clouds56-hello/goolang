//! A default acts like a shortened alias for a named type. Leave the
//! original template intact so inference and impls see its full arity.

use super::*;
use crate::types::{Substitution, substitute};
use order::TypePart;
use std::borrow::Cow;

// Build a single index per declaration, shared by the dependency
// walk and the resolver. Scanning every suffix would be quadratic.
pub(super) type Positions<'a> = BTreeMap<&'a str, (usize, Span)>;

#[derive(Debug)]
pub(super) struct Defaults {
  first: usize,
  // Resolve the last default first. Every suffix is ready when an
  // application that omits just that suffix is resolved.
  reversed: Vec<Ty>,
}

impl Defaults {
  pub(super) fn arguments(&self) -> impl Iterator<Item = (usize, &Ty)> {
    (self.first..).zip(self.reversed.iter().rev())
  }

  pub(super) fn check(&self, name: &str, supplied: usize, slots: usize, span: Span) -> Result<()> {
    if !(self.first..=slots).contains(&supplied) {
      return Err(span.error(format!(
        "`{name}` expects {} to {slots} type arguments, found {supplied}",
        self.first
      )));
    }
    Ok(())
  }

  // Process from left to right. A default can use earlier arguments,
  // including arguments which were themselves supplied by a default.
  pub(super) fn fill(
    &self,
    bound: &mut Substitution,
    slots: usize,
    size: &mut TypeSize,
    span: Span,
  ) -> Result<()> {
    let missing = slots - bound.len();
    for ty in self.reversed[..missing].iter().rev() {
      let value =
        substitute(ty, bound, span)?.ok_or_else(|| span.error("unresolved type default"))?;
      size.include(&value, span)?;
      bound.insert(bound.len(), value);
    }
    Ok(())
  }
}

impl Environment<'_> {
  pub(super) fn resolve_templates<'a>(
    &mut self,
    items: impl Iterator<Item = &'a Item>,
  ) -> Result<()> {
    let mut definitions = BTreeMap::new();
    // Resolve a view's base in the same dependency order as aliases.
    // Its member types can refer back to the view and are resolved later.
    let no_params = TypeParameters::default();
    let mut views = BTreeMap::new();
    let mut dependencies = order::Dependencies::default();
    for item in items {
      let name = item.name.value.as_str();
      let (params, alias) = match &item.kind {
        ItemKind::Alias(params, ty) => (params, Some(ty)),
        ItemKind::PythonClass(base) => {
          views.insert(
            name,
            (
              self.scopes.type_name(&item.name),
              Some(item.public && self.scopes.is_root(item.name.span)),
            ),
          );
          (&no_params, Some(base))
        }
        ItemKind::PythonView(view) => {
          views.insert(name, (self.scopes.type_name(&item.name), None));
          (&no_params, Some(&view.base))
        }
        ItemKind::Struct(params, ..)
        | ItemKind::Enum { params, .. }
        | ItemKind::Interface(params, _) => (params, None),
        _ => continue,
      };
      self.check_generics(&params.names)?;
      if alias.is_none() && params.defaults.is_empty() {
        continue;
      }
      let positions = params
        .names
        .iter()
        .enumerate()
        .map(|(slot, p)| (p.value.as_str(), (slot, p.span)))
        .collect::<Positions<'_>>();
      if let Some(ty) = alias {
        dependencies.type_part(TypePart::Alias(name), ty, &positions, self.scopes)?;
      }
      if !params.defaults.is_empty() {
        let first = params
          .names
          .len()
          .checked_sub(params.defaults.len())
          .ok_or_else(|| item.name.span.error("more defaults than type parameters"))?;
        self.type_defaults.insert(
          name.to_owned(),
          Defaults {
            first,
            reversed: Vec::with_capacity(params.defaults.len()),
          },
        );
        for (offset, ty) in params.defaults.iter().enumerate() {
          dependencies.type_part(
            TypePart::Default(name, first + offset),
            ty,
            &positions,
            self.scopes,
          )?;
        }
      }
      definitions.insert(name, (params, alias, positions));
    }
    for part in dependencies.types()? {
      match part {
        TypePart::Alias(name) => {
          let (params, alias, positions) = &definitions[name];
          let names = &params.names;
          let alias = alias.expect("alias dependencies have a target type");
          let ty = self.resolve_type(
            alias,
            |s| positions.get(s).map(|p| p.0),
            !names.is_empty(),
            names,
          )?;
          let mut used = vec![false; names.len()];
          ty.mark_params(&mut used);
          if let Some(i) = used.iter().position(|b| !b) {
            let p = &names[i];
            return Err(
              p.span
                .error(format!("unused alias parameter `{}`", p.value)),
            );
          }
          let ty = if let Some((view, defines_class)) = views.remove(name) {
            let Ty::PythonClass(class) = ty else {
              return Err(alias.span.error(if defines_class.is_some() {
                "a Python class requires one imported Python base class"
              } else {
                "a Python view requires an imported Python class"
              }));
            };
            if let Some(public) = defines_class {
              self.python.define_class(&view, &class, public);
              Ty::PythonSubclass {
                name: view,
                base: class,
                binding: crate::ir::PythonClass::binding(name).into(),
              }
            } else {
              Ty::PythonView { name: view, class }
            }
          } else {
            ty
          };
          self.types.insert(name.to_owned(), ty);
        }
        TypePart::Default(name, index) => {
          let (params, _, positions) = &definitions[name];
          let offset = index - self.type_defaults[name].first;
          let ty = self.resolve_type(
            &params.defaults[offset],
            |s| positions.get(s).map(|p| p.0),
            index != 0,
            &params.names,
          )?;
          self.type_defaults.get_mut(name).unwrap().reversed.push(ty);
        }
      }
    }
    Ok(())
  }

  // A short explicit expression path has the same template as a
  // corresponding alias. Keeping the supplied positions as parameters
  // allows an inferred `_` to constrain all occurrences in the suffix.
  pub(crate) fn expression_template<'t>(
    &self,
    path: &TypePath,
    ty: &'t Ty,
  ) -> Result<(Cow<'t, Ty>, usize)> {
    let slots = self.type_slots(&path.name);
    let supplied = path.args.len();
    if supplied == 0 || supplied == slots {
      return Ok((Cow::Borrowed(ty), slots));
    }
    let Some(defaults) = self
      .scopes
      .ident(&path.name)
      .and_then(|key| self.type_defaults.get(key))
    else {
      return Ok((Cow::Borrowed(ty), slots));
    };
    let span = path.name.span;
    defaults.check(&path.name.value, supplied, slots, span)?;
    let mut bound = (0..supplied).map(|i| (i, Ty::Param(i))).collect();
    defaults.fill(&mut bound, slots, &mut TypeSize::default(), span)?;
    let ty =
      substitute(ty, &bound, span)?.ok_or_else(|| span.error("unresolved type arguments"))?;
    Ok((Cow::Owned(ty), supplied))
  }
}
