//! A generic declaration can require a type to be well formed. Today
//! the only deferred collection rule is scalar key eligibility. Keep
//! one example of the requiring type per slot for tools and diagnostics.

use super::*;
use crate::types::{Substitution, substitute};
use std::collections::{VecDeque, btree_map::Entry};

#[derive(Debug, Default, Clone)]
pub(crate) struct Requirements {
  pub keys: BTreeMap<usize, Ty>,
  /// Erased parameters whose top-level representation affects T?.
  pub layouts: BTreeSet<usize>,
}

// A collection or a record always has a single representation, even
// with a parameter inside. Only T and T? depend on the caller's layout.
pub(crate) fn layout_parameter(ty: &Ty) -> Option<usize> {
  match ty {
    Ty::Param(slot) => Some(*slot),
    _ => match ty.present_members()? {
      [Ty::Param(slot)] => Some(*slot),
      _ => None,
    },
  }
}

impl Requirements {
  // Recurse through arguments, never through fields. Recursive field
  // references are dependencies between declarations in the graph.
  fn visit(
    &mut self,
    ty: &Ty,
    span: Span,
    nominal: &mut impl FnMut(&mut Self, &str, &[Ty]) -> Result<()>,
  ) -> Result<()> {
    match ty {
      Ty::Dict(key, _) | Ty::Set(key, _) => {
        if let Ty::Param(slot) = **key {
          self.keys.entry(slot).or_insert_with(|| ty.clone());
        } else {
          key.key_kind(span)?;
        }
      }
      Ty::Struct(name, args) | Ty::Enum(name, args) | Ty::Interface(name, args) => {
        nominal(self, name.as_str(), args)?;
      }
      _ => {}
    }
    for part in ty.parts() {
      self.visit(part, span, nominal)?;
    }
    Ok(())
  }

  pub fn observe(
    &mut self,
    data: &BTreeMap<String, Requirements>,
    ty: &Ty,
    span: Span,
    names: &[Ident],
  ) -> Result<()> {
    self.visit(ty, span, &mut |this, name, args| {
      if let Some(requirements) = data.get(name) {
        let types = args.iter().cloned().enumerate().collect();
        for (&slot, example) in &requirements.keys {
          this.apply(slot, example, &types, span, names)?;
        }
      }
      Ok(())
    })
  }

  // A substitution either discharges a requirement now or moves it to
  // a caller's parameter. In particular [T] cannot become a scalar.
  fn apply(
    &mut self,
    slot: usize,
    example: &Ty,
    types: &Substitution,
    span: Span,
    names: &[Ident],
  ) -> Result<Option<usize>> {
    let Some(key) = types.get(&slot) else {
      return Err(
        span
          .error("cannot infer the key type for a collection requirement")
          .help("Supply the missing type argument explicitly."),
      );
    };
    if let Ty::Param(target) = key {
      if let Entry::Vacant(entry) = self.keys.entry(*target) {
        // The example aids diagnostics. A chain of callers can wrap V
        // in arbitrarily many lists, or leave an unused V unbound.
        // Only K is required here. Unit is an equivalent witness when
        // the original value type cannot be written in the caller.
        let ty = match example {
          Ty::Dict(..) => substitute(example, types, span)
            .ok()
            .flatten()
            .unwrap_or_else(|| Ty::dict(key.clone(), Ty::NoneType)),
          Ty::Set(_, frozen) => Ty::set(key.clone(), *frozen),
          _ => unreachable!("only collections impose key requirements"),
        };
        entry.insert(ty);
        return Ok(Some(*target));
      }
    } else {
      key.collection_key(span, names).map_err(|error| {
        let required = substitute(example, types, span).ok().flatten();
        if let Some(ty) = required {
          error.help(format!(
            "The requirement `{}` needs a bool, i32, int, float, str, bytes or None key.",
            ty.named(names)
          ))
        } else {
          error
        }
      })?;
    }
    Ok(None)
  }
}

struct Application {
  caller: usize,
  // A derived function already uses the caller's parameter positions.
  types: Option<Substitution>,
  span: Span,
}

pub(crate) struct Graph {
  pub direct: Vec<Requirements>,
  users: Vec<Vec<Application>>,
}

impl Graph {
  pub fn new(count: usize) -> Self {
    Self {
      direct: vec![Requirements::default(); count],
      users: (0..count).map(|_| Vec::new()).collect(),
    }
  }

  pub fn call(&mut self, caller: usize, callee: usize, types: Substitution, span: Span) {
    self.users[callee].push(Application {
      caller,
      types: Some(types),
      span,
    });
  }

  pub fn helper(&mut self) -> usize {
    let id = self.direct.len();
    self.direct.push(Requirements::default());
    self.users.push(vec![]);
    id
  }

  pub fn derive(&mut self, caller: usize, callee: usize, span: Span) {
    self.users[callee].push(Application {
      caller,
      types: None,
      span,
    });
  }

  // Each (declaration, slot) enters the queue at most once. Long chains
  // and cycles need neither recursion nor repeated passes over bodies.
  pub fn solve<'a>(mut self, names: impl Fn(usize) -> &'a [Ident]) -> Result<Vec<Requirements>> {
    let mut pending = VecDeque::new();
    for (id, needs) in self.direct.iter().enumerate() {
      pending.extend(needs.keys.keys().map(|&slot| (id, slot)));
    }
    while let Some((callee, slot)) = pending.pop_front() {
      let example = self.direct[callee].keys[&slot].clone();
      for usage in &self.users[callee] {
        let needs = &mut self.direct[usage.caller];
        let target = if let Some(types) = &usage.types {
          needs.apply(slot, &example, types, usage.span, names(usage.caller))?
        } else if let Entry::Vacant(entry) = needs.keys.entry(slot) {
          entry.insert(example.clone());
          Some(slot)
        } else {
          None
        };
        if let Some(target) = target {
          pending.push_back((usage.caller, target));
        }
      }
    }
    for (id, needs) in self.direct.iter().enumerate() {
      pending.extend(needs.layouts.iter().map(|&slot| (id, slot)));
    }
    while let Some((callee, slot)) = pending.pop_front() {
      for usage in &self.users[callee] {
        let target = match &usage.types {
          Some(types) => types.get(&slot).and_then(layout_parameter),
          None => Some(slot),
        };
        if let Some(target) = target
          && self.direct[usage.caller].layouts.insert(target)
        {
          pending.push_back((usage.caller, target));
        }
      }
    }
    Ok(self.direct)
  }
}

impl Environment<'_> {
  pub(super) fn infer_data_requirements(&mut self, module: &Module) -> Result<()> {
    let mut declarations: Vec<_> = module
      .items
      .iter()
      .filter_map(|item| match &item.kind {
        ItemKind::Struct(params, ..)
        | ItemKind::Enum { params, .. }
        | ItemKind::Interface(params, _)
        | ItemKind::Alias(params, _) => Some((item, params)),
        _ => None,
      })
      .collect();
    declarations.sort_by_key(|(item, _)| &item.name.value);
    let ids: BTreeMap<_, _> = declarations
      .iter()
      .enumerate()
      .map(|(i, (item, _))| (item.name.value.as_str(), i))
      .collect();
    let mut graph = Graph::new(ids.len());
    for (caller, (item, _)) in declarations.iter().enumerate() {
      let name = item.name.value.as_str();
      let mut observe = |ty: &Ty, span: Span| {
        graph.direct[caller].visit(ty, span, &mut |_, key, args| {
          if let Some(&callee) = ids.get(key) {
            graph.users[callee].push(Application {
              caller,
              types: Some(args.iter().cloned().enumerate().collect()),
              span,
            });
          }
          Ok(())
        })
      };
      match &item.kind {
        ItemKind::Struct(_, fields, _) => {
          for ((_, ty), (_, syntax)) in self.structs[name].iter().zip(fields) {
            observe(ty, syntax.span)?;
          }
        }
        ItemKind::Enum { variants, .. } => {
          for ((_, types), (_, fields)) in self.enums[name].iter().zip(variants) {
            for (ty, syntax) in types.iter().zip(fields) {
              observe(ty, syntax.span)?;
            }
          }
        }
        ItemKind::Interface(..) => {
          for method in &self.interfaces[name] {
            observe(&method.signature, method.name.span)?;
          }
        }
        ItemKind::Alias(_, syntax) => observe(&self.types[name], syntax.span)?,
        _ => unreachable!(),
      }
    }
    self.data_requirements = declarations
      .iter()
      .zip(graph.solve(|i| &declarations[i].1.names)?)
      .filter(|(_, needs)| !needs.keys.is_empty())
      .map(|((item, _), needs)| (item.name.value.clone(), needs))
      .collect();
    // A default must itself be valid. A reference to an earlier
    // parameter is checked when that default is actually selected.
    for (name, defaults) in &self.type_defaults {
      let params = declarations[ids[name.as_str()]].1;
      for ((slot, ty), syntax) in defaults.arguments().zip(&params.defaults) {
        Requirements::default().observe(&self.data_requirements, ty, syntax.span, &params.names)?;
        if self
          .data_requirements
          .get(name)
          .is_some_and(|r| r.keys.contains_key(&slot))
        {
          ty.collection_key(syntax.span, &params.names)?;
        }
      }
    }
    for sig in &mut self.functions {
      let mut needs = Requirements::default();
      let mut observe = |ty, span| needs.observe(&self.data_requirements, ty, span, sig.generics);
      for (ty, span) in &sig.requirements {
        observe(ty, *span)?;
      }
      // Even an associated function without a receiver is reached
      // through an application of its owner, e.g. Index::<K>::new().
      let ItemKind::Function {
        implementation,
        params,
        result,
        bounds,
        ..
      } = &sig.source.kind
      else {
        unreachable!()
      };
      if let Some(implementation) = implementation {
        let owner = &implementation.target;
        let key = self.scopes.ident(owner).unwrap();
        observe(&self.types[key], owner.span)?;
      }
      for (ty, (_, syntax)) in sig.params.iter().zip(params) {
        observe(ty, syntax.span)?;
      }
      observe(&sig.result, result.span)?;
      for (bound, (_, syntax)) in sig.bounds.iter().zip(bounds) {
        observe(&bound.contract, syntax.span)?;
      }
      sig.inferred = needs;
    }
    Ok(())
  }
}
