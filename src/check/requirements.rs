//! Discover obligations while checking real expressions and selected
//! calls. A preliminary lowering is reusable when no key evidence is
//! needed. Otherwise lower again with the solved closure layouts.

use super::*;
use crate::{
  resolve::{Signature, requirements::Graph},
  types::Substitution,
};
use generated::Derived;

pub(super) struct Inference {
  current: usize,
  graph: Graph,
  helpers: BTreeMap<(Derived, Ty), usize>,
}

pub(super) type HelperKeys = BTreeMap<(Derived, Ty), Vec<usize>>;

impl Inference {
  pub(super) fn new(env: &Environment<'_>) -> Self {
    let mut graph = Graph::new(env.functions.len());
    for (needs, sig) in graph.direct.iter_mut().zip(&env.functions) {
      *needs = sig.inferred.clone();
    }
    Self {
      current: 0,
      graph,
      helpers: BTreeMap::new(),
    }
  }

  pub(super) fn derive(&mut self, key: &(Derived, Ty), span: Span) {
    let id = *self
      .helpers
      .entry(key.clone())
      .or_insert_with(|| self.graph.helper());
    self.graph.derive(self.current, id, span);
  }

  pub(super) fn begin_helper(&mut self, key: &(Derived, Ty)) {
    self.current = self.helpers[key];
  }

  pub(super) fn solve(self, env: &mut Environment<'_>) -> Result<Option<HelperKeys>> {
    let mut solved = self
      .graph
      .solve(|id| env.functions.get(id).map_or(&[], |sig| sig.generics))?;
    if solved.iter().all(|needs| needs.keys.is_empty()) {
      return Ok(None);
    }
    let mut helpers = BTreeMap::new();
    for (key, id) in self.helpers {
      if !solved[id].keys.is_empty() {
        helpers.insert(key, solved[id].keys.keys().copied().collect());
      }
    }
    for (sig, needs) in env.functions.iter_mut().zip(solved.drain(..)) {
      if !needs.keys.is_empty() {
        // A source caller supplies the key kind. A host has no such
        // argument, just as it cannot supply an interface method table.
        sig.public = false;
        sig.inferred = needs;
      }
    }
    Ok(Some(helpers))
  }
}

impl Generated {
  pub(super) fn source(&mut self, id: usize) {
    if let Some(inference) = &mut self.inference {
      inference.current = id;
    }
  }
}

fn name(slot: usize, span: Span) -> Ident {
  Ident::from_local_key(format!("$key{slot}"), span)
}

impl Builder<'_, '_> {
  // Built-in functions used as values and collection interface methods
  // run in private closures. Only capture keys their body actually uses.
  pub(super) fn inherit_keys(&mut self, outer: &BTreeMap<String, Binding>) {
    for (name, binding) in outer {
      if name.starts_with("$key") {
        self.vars.insert(
          name.clone(),
          Binding {
            outer: true,
            ..binding.clone()
          },
        );
      }
    }
  }

  pub(super) fn require_type(&mut self, ty: &Ty, span: Span) -> Result<()> {
    if let Some(inference) = &mut self.generated.inference {
      let needs = &mut inference.graph.direct[inference.current];
      needs.observe(&self.env.data_requirements, ty, span, self.generics)?;
    }
    Ok(())
  }

  // Use the same capture machinery as interface bounds. The scalar
  // tag follows the method tables, in declaration parameter order.
  pub(super) fn bind_keys(&mut self, sig: &Signature<'_>, tables: &mut Vec<Reg>) {
    if self.generated.inference.is_some() {
      return;
    }
    self.bind_key_slots(sig.inferred.keys.keys().copied(), sig.name.span, tables);
  }

  pub(super) fn bind_key_slots(
    &mut self,
    slots: impl IntoIterator<Item = usize>,
    span: Span,
    tables: &mut Vec<Reg>,
  ) {
    for slot in slots {
      let tag = self.value(Ty::I32, Op::Field(0, tables.len() as Reg + 1));
      tables.push(tag.reg);
      self.bind(&name(slot, span), tag, false);
    }
  }

  pub(super) fn key_tag(&mut self, slot: usize, span: Span) -> Result<Reg> {
    if self.generated.inference.is_some() {
      // A preliminary body that mentions a generic key will be rebuilt.
      return Ok(0);
    }
    Ok(self.read(&name(slot, span))?.reg)
  }

  pub(super) fn call_keys(
    &mut self,
    id: usize,
    types: &Substitution,
    span: Span,
    tables: &mut Vec<Reg>,
  ) -> Result<()> {
    let sig = &self.env.functions[id];
    if sig.generics.is_empty() {
      return Ok(());
    }
    if let Some(inference) = &mut self.generated.inference {
      let needs = &mut inference.graph.direct[inference.current];
      for ty in types.values() {
        needs.observe(&self.env.data_requirements, ty, span, self.generics)?;
      }
      inference
        .graph
        .call(inference.current, id, types.clone(), span);
    } else {
      for slot in sig.inferred.keys.keys() {
        let key = types
          .get(slot)
          .ok_or_else(|| span.error("cannot infer the key type for a collection requirement"))?;
        let reg = match key {
          Ty::Param(index) => self.key_tag(*index, span)?,
          _ => self.op(Op::Int(key.key_kind(span)? as i32)),
        };
        tables.push(reg);
      }
    }
    Ok(())
  }
}
